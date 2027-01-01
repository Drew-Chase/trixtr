//! Whether a release is the issue someone wants, and how sure that is.

use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{Connection, OptionalExtension};
use serde::Serialize;

use crate::comics::filename::{Kind, Parsed, key, parse_name, tidy_number};
use crate::library::store::{same_publisher, year_of};

/// An issue to look for.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Target {
    pub issue: i64,
    /// Names it may go by: the series', the run's and older ones.
    pub names: Vec<String>,
    pub publisher: Option<String>,
    pub run_year: Option<i32>,
    pub kind: Kind,
    pub number: String,
    pub year: Option<i32>,
}

impl Target {
    pub fn load(c: &Connection, issue: i64) -> rusqlite::Result<Option<Self>> {
        let found = c
            .query_row(
                "SELECT s.name, r.name, COALESCE(r.publisher, s.publisher), r.year, i.kind, i.number,
                        COALESCE(i.store_date, i.cover_date), s.id
                 FROM issues i JOIN runs r ON r.id = i.run_id JOIN series s ON s.id = r.series_id WHERE i.id = ?1",
                [issue],
                |r| {
                    Ok((
                        Self {
                            issue,
                            names: vec![r.get(0)?, r.get(1)?],
                            publisher: r.get(2)?,
                            run_year: r.get(3)?,
                            kind: Kind::parse(&r.get::<_, String>(4)?),
                            number: r.get(5)?,
                            year: r.get::<_, Option<String>>(6)?.as_deref().and_then(year_of),
                        },
                        r.get::<_, i64>(7)?,
                    ))
                },
            )
            .optional()?;
        let Some((mut target, series)) = found else {
            return Ok(None);
        };
        let aliases: Vec<String> = c
            .prepare("SELECT key FROM series_aliases WHERE series_id = ?1")?
            .query_map([series], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        target.names.extend(aliases);
        target.names.dedup();
        Ok(Some(target))
    }

    fn is_named(&self, name: &str) -> bool {
        let k = key(name);
        self.names.iter().any(|n| key(n) == k)
    }

    /// What to ask for to see all of its run.
    pub fn run_search(&self) -> Option<String> {
        let first = self.searches().into_iter().next()?;
        let (name, _) = first.rsplit_once(' ')?;
        (self.kind == Kind::Issue && !name.trim().is_empty()).then(|| name.trim().to_string())
    }

    /// What to ask an indexer for, the likeliest first.
    pub fn searches(&self) -> Vec<String> {
        let name: String = self
            .names
            .first()
            .map_or("", |n| n.as_str())
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '\'' {
                    c
                } else {
                    ' '
                }
            })
            .collect::<String>()
            .replace('\'', "");
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        let extra = match self.kind {
            Kind::Annual => " annual",
            _ => "",
        };
        let digits = self.number.chars().take_while(char::is_ascii_digit).count();
        let padded = format!(
            "{}{}",
            "0".repeat(3usize.saturating_sub(digits)),
            self.number
        );
        let mut out = vec![format!("{name}{extra} {padded}")];
        if padded != self.number {
            out.push(format!("{name}{extra} {}", self.number));
        }
        out
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Score {
    pub score: i64,
    /// What speaks for and against it.
    pub reasons: Vec<String>,
    /// Why it can't be the issue at all.
    pub rejected: Option<String>,
}

static PACK: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)#?\b\d{1,3}\s*(?:-|–|to|thru)\s*#?\d{1,4}\b|\b(?:complete|collection|pack|series\s+\d+-\d+)\b").unwrap()
});
static LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)[\s._(\[-](french|german|spanish|italian|dutch|polish|portuguese|russian|nl|fr|ger|esp|ita)[\s._)\]-]").unwrap()
});
static OTHER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(mkv|mp4|x26[45]|1080p|720p|2160p|epub|mobi|mp3|flac|audiobook|m4b)\b")
        .unwrap()
});

const MB: u64 = 1024 * 1024;

/// Judge a release by its name and size. `parsed` is its name, read.
pub fn score(target: &Target, title: &str, parsed: &Parsed, size: u64) -> Score {
    let mut out = Score::default();
    let no = |why: &str| Score {
        score: 0,
        reasons: Vec::new(),
        rejected: Some(why.into()),
    };
    if !target.is_named(&parsed.series) {
        return no("another series");
    }
    if parsed.kind == Kind::Collected && target.kind != Kind::Collected {
        return no("a collected edition, not the issue");
    }
    if parsed.kind != target.kind {
        return no("not the same kind of comic");
    }
    if PACK.is_match(title) {
        return no("several issues in one");
    }
    if OTHER.is_match(title) {
        return no("not a comic");
    }
    if LANGUAGE.is_match(title) {
        return no("a translation");
    }
    match &parsed.number {
        Some(n) if *n == tidy_number(&target.number) => {}
        Some(n) => return no(&format!("issue {n}")),
        None => return no("no issue number"),
    }
    if let (Some(a), Some(b)) = (&parsed.publisher, &target.publisher)
        && !same_publisher(a, b)
    {
        return no("another publisher");
    }
    if let (Some(a), Some(b)) = (parsed.run_year, target.run_year)
        && a != b
    {
        return no(&format!("the run of {a}"));
    }
    out.score = 70;
    out.reasons.push("series and number match".into());
    if parsed.run_year.is_some() && parsed.run_year == target.run_year {
        out.score += 20;
        out.reasons.push("same run".into());
    }
    match (parsed.year, target.year) {
        // Cover dates and shop dates fall in different years around New Year
        (Some(a), Some(b)) if a.abs_diff(b) <= 1 => {
            out.score += 20;
            out.reasons.push(format!("from {a}"));
        }
        (Some(a), Some(b)) => {
            // Collections of scans are often named for their run's year
            if Some(a) == target.run_year {
                out.score += 5;
                out.reasons.push(format!("{a} is the run's year"));
            } else {
                return no(&format!("from {a}, not {b}"));
            }
        }
        (None, _) => out.reasons.push("doesn't say its year".into()),
        (_, None) => out.reasons.push("the issue's date isn't known".into()),
    }
    if size > 0 && size < 2 * MB {
        out.score -= 40;
        out.reasons.push("far too small".into());
    } else if size > 800 * MB {
        out.score -= 25;
        out.reasons.push("very large for one issue".into());
    } else {
        out.score += 5;
    }
    if title.to_lowercase().contains("pdf") {
        out.score -= 5;
        out.reasons.push("a PDF".into());
    }
    out.score = out.score.clamp(0, 100);
    out
}

pub fn judge(target: &Target, title: &str, size: u64) -> Score {
    score(target, title, &parse_name(title), size)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn batman() -> Target {
        Target {
            issue: 1,
            names: vec!["Batman".into()],
            publisher: Some("DC Comics".into()),
            run_year: Some(2016),
            kind: Kind::Issue,
            number: "50".into(),
            year: Some(2018),
        }
    }

    #[test]
    fn only_the_issue_itself_will_do() {
        let t = batman();
        let sure = judge(&t, "Batman 050 (2018) (Digital) (Group)", 60 * MB);
        assert!(sure.score >= 90, "{sure:?}");
        assert!(judge(&t, "Batman.050.2018.Digital.Comic", 60 * MB).score >= 90);
        for (title, why) in [
            ("Batman 051 (2018) (Digital)", "another number"),
            ("Batman 050 (2015) (Digital)", "the run before"),
            ("Detective Comics 050 (2018)", "another series"),
            ("Batman Vol. 50 (2018) (TPB)", "a book"),
            ("Batman 001-050 (2018)", "a pack"),
            ("Batman Annual 050 (2018)", "an annual"),
            ("Batman 050 (2018) (French)", "a translation"),
            ("Batman.050.2018.1080p.x264", "a video"),
        ] {
            assert!(
                judge(&t, title, 60 * MB).rejected.is_some(),
                "{title} is {why}"
            );
        }
        let unsure = judge(&t, "Batman 050", 60 * MB);
        assert!(unsure.rejected.is_none() && unsure.score < 80, "{unsure:?}");
        assert!(judge(&t, "Batman 050 (2018)", MB).score < 80, "too small");
    }

    #[test]
    fn a_book_never_stands_in_for_an_issue() {
        let t = Target {
            names: vec!["Batman: Off-World".into()],
            number: "1".into(),
            year: Some(2025),
            run_year: None,
            ..batman()
        };
        let s = judge(
            &t,
            "DC.Comics-Batman.Off-World.Vol.01.2025.HYBRID.COMIC",
            300 * MB,
        );
        assert!(s.rejected.unwrap().contains("collected"));
        assert_eq!(t.searches(), ["Batman Off World 001", "Batman Off World 1"]);
    }
}
