//! What a comic's file name says: series, issue, year, volume.
//!
//! Handles scanner names (`Batman 050 (2018) (Digital) (Group).cbz`), tidy
//! ones (`Batman (2016) #050.cbz`) and release names
//! (`DC.Comics-Batman.Off-World.Vol.01.2025.HYBRID.COMIC`).

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    #[default]
    Issue,
    Annual,
    Special,
    /// A trade paperback, omnibus or other book collecting issues.
    Collected,
}

impl Kind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Issue => "issue",
            Self::Annual => "annual",
            Self::Special => "special",
            Self::Collected => "collected",
        }
    }

    pub fn parse(s: &str) -> Self {
        match s {
            "annual" => Self::Annual,
            "special" => Self::Special,
            "collected" => Self::Collected,
            _ => Self::Issue,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Parsed {
    pub series: String,
    pub kind: Kind,
    /// The issue, or the volume of a collected edition. None: it has none.
    pub number: Option<String>,
    /// The year this issue came out.
    pub year: Option<i32>,
    /// The year its run started.
    pub run_year: Option<i32>,
    /// "Vol. 2" of the series, when it isn't a book's own number.
    pub volume: Option<u32>,
    pub title: Option<String>,
    pub publisher: Option<String>,
}

const PUBLISHERS: &[&str] = &[
    "DC Comics",
    "DC",
    "Marvel Comics",
    "Marvel",
    "Image Comics",
    "Image",
    "Dark Horse Comics",
    "Dark Horse",
    "IDW Publishing",
    "IDW",
    "Boom! Studios",
    "Boom Studios",
    "BOOM!",
    "Dynamite Entertainment",
    "Dynamite",
    "Valiant",
    "Oni Press",
    "Vertigo",
    "Archie Comics",
    "Archie",
    "Titan Comics",
    "Titan",
    "Viz Media",
    "Viz",
    "Kodansha",
    "Yen Press",
    "Rebellion",
    "AfterShock Comics",
    "AfterShock",
    "Vault Comics",
    "Vault",
    "Mad Cave",
    "Ablaze",
    "Skybound",
    "Wildstorm",
    "Fantagraphics",
    "Top Cow",
    "Zenescope",
    "AWA Studios",
    "DSTLRY",
];

/// The publisher a folder or prefix names, if it is one.
pub fn publisher(name: &str) -> Option<&'static str> {
    let wanted = key(name);
    PUBLISHERS.iter().copied().find(|p| key(p) == wanted)
}

/// A name without case, accents on punctuation, or a leading "The", so
/// "The Sandman", "Sandman" and "sandman" are the same series.
pub fn key(name: &str) -> String {
    let lower = name.to_lowercase().replace('&', " and ");
    let mut words: Vec<String> = lower
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
        .map(|w| w.chars().filter(|c| c.is_alphanumeric()).collect())
        .filter(|w: &String| !w.is_empty())
        .collect();
    if words.len() > 1 && words[0] == "the" {
        words.remove(0);
    }
    words.concat()
}

/// Where an issue number sorts: "1.5" after "1", "1b" after "1a", "-1" first.
pub fn sort_value(number: &str) -> f64 {
    let n = number.trim().replace('½', ".5");
    let (sign, digits) = match n.strip_prefix('-') {
        Some(rest) => (-1.0, rest),
        None => (1.0, n.as_str()),
    };
    let end = digits
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(digits.len());
    let Ok(value) = digits[..end].trim_end_matches('.').parse::<f64>() else {
        return 1e9;
    };
    let suffix = digits[end..]
        .chars()
        .find(|c| c.is_alphabetic())
        .map_or(0.0, |c| {
            f64::from(c.to_ascii_lowercase() as u32 % 32) / 1000.0
        });
    sign * value + suffix
}

/// "007" and "7" are one issue: no leading zeros, "½" as it is written.
pub fn tidy_number(number: &str) -> String {
    let n = number.trim().trim_start_matches('#').trim();
    let (sign, rest) = match n.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", n),
    };
    let trimmed = rest.trim_start_matches('0');
    let body = if trimmed.is_empty() {
        "0".to_string()
    } else if trimmed.starts_with(|c: char| c.is_ascii_digit() || c == '½') {
        trimmed.to_string()
    } else {
        format!("0{trimmed}")
    };
    let body = match body.split_once('.') {
        Some((a, b)) if b.chars().all(|c| c == '0') => a.to_string(),
        _ => body,
    };
    format!("{sign}{}", body.to_lowercase())
}

macro_rules! re {
    ($name:ident, $pattern:expr) => {
        static $name: LazyLock<Regex> = LazyLock::new(|| Regex::new($pattern).unwrap());
    };
}

re!(GROUP, r"\(([^()]*)\)|\[([^\[\]]*)\]|\{([^{}]*)\}");
re!(YEAR, r"\b(19[2-9]\d|20\d\d)\b");
re!(OF, r"(?i)\s*\bof\s*\d{1,3}\b");
re!(
    BOOK,
    r"(?i)\b(tpb|trade paperback|omnibus|deluxe edition|hardcover|hc|compendium|graphic novel|ogn|gn|epic collection|complete collection|collected edition|collection|absolute edition|treasury edition|library edition)\b"
);
re!(ANNUAL, r"(?i)\bannual\b");
re!(
    SPECIAL,
    r"(?i)\b(special|one[- ]shot|fcbd|free comic book day)\b"
);
// "Vol. 2", "Volume 2", "v2"
re!(VOLUME, r"(?i)\b(?:volume|vol\.?|v|book|tome)\s*(\d{1,4})\b");
re!(
    HASH,
    r"#\s*(-?\d+(?:\.\d+)?[a-z]?\b|-?\d*½|[a-z]{1,2}\d*\b)"
);
re!(
    NUMBER,
    r"(?i)(?:^|\s)(-?\d{1,4}(?:\.\d{1,2})?(?:½|[a-c]\b|\.(?:mu|hu|inh|now|lr)\b)?|½)(?:\s|$)"
);
re!(
    NOISE,
    r"(?i)\b(hybrid|comic|comics|ebook|retail|digital|web-?rip|web|c2c|scan|scans|cbr|cbz|pdf|hd|repack|proper|english|eng|fixed|decensored|zone|empire|glorith|nogroup|books)\b.*$"
);
re!(SPACES, r"\s+");

fn year_in(text: &str) -> Option<i32> {
    YEAR.find(text).and_then(|m| m.as_str().parse().ok())
}

fn clean(text: &str) -> String {
    SPACES
        .replace_all(text, " ")
        .trim_matches(|c: char| c.is_whitespace() || matches!(c, '-' | '–' | ',' | ':' | '_' | '.'))
        .to_string()
}

/// "night of the owls" as "Night of the Owls". A name with any capital is left
/// as its writer meant it.
pub fn capitalized(name: &str) -> String {
    if name.chars().any(char::is_uppercase) {
        return name.to_string();
    }
    let small = [
        "a", "an", "and", "at", "by", "for", "in", "of", "on", "or", "the", "to", "vs",
    ];
    let words = name.split(' ').enumerate().map(|(i, w)| {
        let mut c = w.chars();
        match c.next() {
            Some(first) if i == 0 || !small.contains(&w) => first.to_uppercase().chain(c).collect(),
            _ => w.to_string(),
        }
    });
    words.collect::<Vec<String>>().join(" ")
}

/// A run's folder: "Batman (2016)" or "Batman Vol. 3 (2016)".
fn folder(name: &str) -> (String, Option<i32>) {
    let year = GROUP
        .captures_iter(name)
        .filter_map(|c| c.get(1).or(c.get(2)))
        .find_map(|g| year_in(g.as_str()));
    let plain = VOLUME
        .replace_all(&GROUP.replace_all(name, " "), " ")
        .into_owned();
    (clean(&plain), year)
}

/// Parse a name on its own, without its folder.
pub fn parse_name(stem: &str) -> Parsed {
    let mut out = Parsed::default();
    let mut text = stem.replace('_', " ").replace("%20", " ");
    // Release names put dots where spaces were, "1.5" aside.
    let release = !text.contains(' ') && text.matches('.').count() >= 2;
    if release {
        let chars: Vec<char> = text.chars().collect();
        let digit = |i: Option<usize>| {
            i.and_then(|i| chars.get(i))
                .is_some_and(char::is_ascii_digit)
        };
        text = chars
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let decimal = digit(i.checked_sub(1)) && digit(Some(i + 1)) && !digit(Some(i + 2));
                if *c == '.' && !decimal { ' ' } else { *c }
            })
            .collect();
    }

    // "DC Comics-Batman"
    if let Some((before, after)) = text.split_once('-')
        && let Some(p) = publisher(before)
        && !after.trim().is_empty()
    {
        out.publisher = Some(p.into());
        text = after.trim().to_string();
    }

    // What is in brackets: years, and scanners' notes
    let mut first_group = None;
    for group in GROUP.captures_iter(&text) {
        let inner = group
            .iter()
            .skip(1)
            .flatten()
            .next()
            .map_or("", |m| m.as_str());
        if let Some(y) = year_in(inner) {
            out.year.get_or_insert(y);
            first_group.get_or_insert(group.get(0).map_or(0, |m| m.start()));
        }
        if let Some(p) = publisher(inner) {
            out.publisher.get_or_insert(p.into());
        }
        if BOOK.is_match(inner) {
            out.kind = Kind::Collected;
        }
    }
    let plain = GROUP.replace_all(&text, "  ").into_owned();
    let plain = OF.replace_all(&plain, " ").into_owned();
    let mut rest = SPACES.replace_all(&plain, " ").trim().to_string();

    if release {
        // The year, then what the release group says about it
        let years: Vec<_> = YEAR.find_iter(&rest).collect();
        if let Some(m) = years.last().filter(|m| m.start() > 0) {
            out.year = m.as_str().parse().ok();
            rest.truncate(m.start());
        } else {
            rest = NOISE.replace(&rest, "").into_owned();
        }
        rest = rest.trim().to_string();
    }

    // "v2016" is the run's year, "v2" its volume
    let volume = VOLUME.captures(&rest).map(|c| {
        let whole = c.get(0).map_or(0..0, |m| m.range());
        (c[1].parse::<u32>().unwrap_or(0), whole)
    });
    let hash = HASH
        .captures(&rest)
        .and_then(|c| Some((c.get(1)?.as_str().to_string(), c.get(0)?.range())));
    let is_year = |n: &str| n.len() == 4 && YEAR.is_match(n);
    // The last loose number, unless it can only be a year
    let loose = {
        let mut found = None;
        let mut from = 0;
        while let Some(c) = NUMBER.captures_at(&rest, from) {
            let Some(m) = c.get(1) else { break };
            let in_volume = volume
                .as_ref()
                .is_some_and(|(_, r)| r.start < m.end() && m.start() < r.end);
            if !in_volume && !is_year(m.as_str()) {
                found = Some((m.as_str().to_string(), m.range()));
            }
            from = m.end();
        }
        // "Spider-Man 2099" has no issue number, but "52" is a series
        found.filter(|(_, r)| r.start > 0 || rest.len() > r.end)
    };
    let number = hash.or(loose.filter(|(_, r)| {
        // "Batman Vol. 1 - 100 Bullets": a number in a book's title isn't its own
        volume
            .as_ref()
            .is_none_or(|(_, v)| r.start >= v.end && !rest[v.end..r.start].contains('-'))
    }));

    let mut end = rest.len();
    let mut after = rest.len();
    if let Some((n, range)) = &number {
        out.number = Some(tidy_number(n));
        (end, after) = (range.start, range.end);
    }
    if let Some((v, range)) = &volume {
        if (1900..2100).contains(v) {
            out.run_year = Some(*v as i32);
        } else if number.is_some() {
            out.volume = Some(*v);
        } else {
            out.kind = Kind::Collected;
            out.number = Some(v.to_string());
            after = range.end;
        }
        end = end.min(range.start);
    }
    let mut series = rest[..end].to_string();
    let title = clean(rest.get(after..).unwrap_or_default());

    if let Some(m) = ANNUAL.find(&series) {
        out.kind = Kind::Annual;
        series.truncate(m.start());
        out.number.get_or_insert_with(|| "1".into());
    } else if BOOK.is_match(&series) || BOOK.is_match(&title) {
        out.kind = Kind::Collected;
        if out.number.is_some() {
            series = BOOK.replace_all(&series, " ").into_owned();
        }
    } else if out.number.is_none() && SPECIAL.is_match(&series) {
        out.kind = Kind::Special;
    }

    // "Batman - Hush 01" keeps its dash; only a year ends the name
    if out.number.is_none()
        && let Some(at) = first_group
        && !release
    {
        series = GROUP.replace_all(&text[..at], " ").into_owned();
    }
    // "Batman (2016) 050 (2018)": a year before the number is the run's
    if let (Some(at), Some(year), Some((n, _))) = (first_group, out.year, &number)
        // Brackets blanked out, so "1" isn't found in "(2012)"
        && let Some(number_at) = GROUP
            .replace_all(&text, |c: &regex::Captures| " ".repeat(c[0].len()))
            .rfind(n.as_str())
        && at < number_at
    {
        out.run_year.get_or_insert(year);
        out.year = GROUP
            .captures_iter(&text[number_at..])
            .find_map(|c| year_in(&c[0]));
    }
    out.series = clean(&series);
    if out.series.is_empty() {
        out.series = clean(&rest);
        if out
            .number
            .as_deref()
            .is_some_and(|n| tidy_number(&out.series) == n)
        {
            out.number = None;
        }
    }
    out.title = Some(clean(&NOISE.replace(&title, ""))).filter(|t| t.len() > 1);
    out
}

/// Parse a file's name, with its folder filling in what the name leaves out.
/// `root` is the library's folder, whose own name says nothing.
pub fn parse_path(path: &Path, root: &Path) -> Parsed {
    let stem = path
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    let mut out = parse_name(&stem);
    let folders: Vec<String> = path
        .strip_prefix(root)
        .ok()
        .and_then(Path::parent)
        .map(|p| {
            p.components()
                .rev()
                .map(|c| c.as_os_str().to_string_lossy().into_owned())
                .collect()
        })
        .unwrap_or_default();
    if out.publisher.is_none() {
        out.publisher = folders.iter().find_map(|f| publisher(f)).map(Into::into);
    }
    let Some(parent) = folders.iter().find(|f| publisher(f).is_none()) else {
        return out;
    };
    let (name, year) = folder(parent);
    let nameless = key(&out.series).chars().all(|c| c.is_ascii_digit())
        || matches!(key(&out.series).as_str(), "issue" | "chapter" | "no");
    if nameless && !name.is_empty() && key(&name) != key(&out.series) {
        // "Batman (2016)/001.cbz"
        if out.number.is_none() {
            out.number = Some(tidy_number(&out.series));
        }
        out.series = name.clone();
    }
    if year.is_some() && key(&name) == key(&out.series) {
        out.run_year = out.run_year.or(year);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(name: &str, series: &str, number: Option<&str>, kind: Kind, year: Option<i32>) {
        let p = parse_name(name);
        assert_eq!(
            (p.series.as_str(), p.number.as_deref(), p.kind, p.year),
            (series, number, kind, year),
            "{name}: {p:?}"
        );
    }

    #[test]
    fn only_all_lowercase_names_get_capitals() {
        assert_eq!(capitalized("night of the owls"), "Night of the Owls");
        assert_eq!(capitalized("the boys"), "The Boys");
        assert_eq!(capitalized("iZombie"), "iZombie");
        assert_eq!(capitalized("DC vs. Vampires"), "DC vs. Vampires");
    }

    #[test]
    fn scanner_names() {
        use Kind::*;
        check(
            "Batman 050 (2018) (Digital) (Zone-Empire)",
            "Batman",
            Some("50"),
            Issue,
            Some(2018),
        );
        check("Batman #50", "Batman", Some("50"), Issue, None);
        check(
            "The Amazing Spider-Man 001 (2022) (Digital)",
            "The Amazing Spider-Man",
            Some("1"),
            Issue,
            Some(2022),
        );
        check(
            "Saga 01 (of 06) (2012)",
            "Saga",
            Some("1"),
            Issue,
            Some(2012),
        );
        check(
            "Spider-Man 2099 003 (1993)",
            "Spider-Man 2099",
            Some("3"),
            Issue,
            Some(1993),
        );
        check(
            "100 Bullets 012 (2000)",
            "100 Bullets",
            Some("12"),
            Issue,
            Some(2000),
        );
        check("52 033 (2007)", "52", Some("33"), Issue, Some(2007));
        check(
            "X-Men '92 002 (2016)",
            "X-Men '92",
            Some("2"),
            Issue,
            Some(2016),
        );
        check("Wolverine #½", "Wolverine", Some("½"), Issue, None);
        check(
            "Uncanny X-Men #-1 (1997)",
            "Uncanny X-Men",
            Some("-1"),
            Issue,
            Some(1997),
        );
        check(
            "Batman 023.1 - Joker (2013)",
            "Batman",
            Some("23.1"),
            Issue,
            Some(2013),
        );
        check(
            "Batman Annual 002 (2017)",
            "Batman",
            Some("2"),
            Annual,
            Some(2017),
        );
        check(
            "Batman_-_White_Knight_003_(2017)",
            "Batman - White Knight",
            Some("3"),
            Issue,
            Some(2017),
        );
        check(
            "Batman - Year One (1987)",
            "Batman - Year One",
            None,
            Issue,
            Some(1987),
        );
    }

    #[test]
    fn books() {
        use Kind::*;
        check(
            "Saga v01 (2012) (Digital)",
            "Saga",
            Some("1"),
            Collected,
            Some(2012),
        );
        check(
            "Saga Vol. 1 - Chapter One (2012)",
            "Saga",
            Some("1"),
            Collected,
            Some(2012),
        );
        check(
            "One Piece v012 (2005) (Digital)",
            "One Piece",
            Some("12"),
            Collected,
            Some(2005),
        );
        check(
            "Invincible Compendium 2 (2013)",
            "Invincible",
            Some("2"),
            Collected,
            Some(2013),
        );
        check(
            "Batman - Hush TPB (2009)",
            "Batman - Hush TPB",
            None,
            Collected,
            Some(2009),
        );
        assert_eq!(
            parse_name("Saga Vol. 1 - Chapter One (2012)")
                .title
                .as_deref(),
            Some("Chapter One")
        );
    }

    #[test]
    fn runs_and_volumes() {
        let p = parse_name("Batman (2016) #050 (2018)");
        assert_eq!(
            (p.run_year, p.year, p.number.as_deref()),
            (Some(2016), Some(2018), Some("50")),
            "{p:?}"
        );
        let p = parse_name("Batman v3 050 (2018)");
        assert_eq!(
            (p.volume, p.number.as_deref(), p.series.as_str(), p.kind),
            (Some(3), Some("50"), "Batman", Kind::Issue),
            "{p:?}"
        );
        let p = parse_name("Batman V2016 #050 (2018)");
        assert_eq!(
            (p.run_year, p.number.as_deref()),
            (Some(2016), Some("50")),
            "{p:?}"
        );
    }

    #[test]
    fn release_names() {
        let p = parse_name("DC.Comics-Batman.Off-World.Vol.01.2025.HYBRID.COMIC");
        assert_eq!(
            p,
            Parsed {
                series: "Batman Off-World".into(),
                kind: Kind::Collected,
                number: Some("1".into()),
                year: Some(2025),
                publisher: Some("DC Comics".into()),
                ..Default::default()
            }
        );
        let p = parse_name("Batman.No.158.2025.HYBRID.COMIC.eBook-GRP");
        assert_eq!(
            (p.number.as_deref(), p.year),
            (Some("158"), Some(2025)),
            "{p:?}"
        );
        let p = parse_name("Absolute.Batman.012.2025.Digital.Comic-GRP");
        assert_eq!(
            (p.series.as_str(), p.number.as_deref(), p.kind),
            ("Absolute Batman", Some("12"), Kind::Issue),
            "{p:?}"
        );
    }

    #[test]
    fn folders_fill_in() {
        let root = Path::new("/comics");
        let p = parse_path(
            Path::new("/comics/DC Comics/Batman (2016)/Batman 050 (2018).cbz"),
            root,
        );
        assert_eq!(
            (
                p.series.as_str(),
                p.run_year,
                p.year,
                p.publisher.as_deref()
            ),
            ("Batman", Some(2016), Some(2018), Some("DC Comics"))
        );
        let p = parse_path(Path::new("/comics/Saga (2012)/007.cbz"), root);
        assert_eq!(
            (p.series.as_str(), p.number.as_deref(), p.run_year),
            ("Saga", Some("7"), Some(2012)),
            "{p:?}"
        );
        // The library's own folder isn't a series
        let p = parse_path(Path::new("/comics/Saga 3.cbz"), root);
        assert_eq!(
            (p.series.as_str(), p.number.as_deref()),
            ("Saga", Some("3"))
        );
    }

    #[test]
    fn numbers_sort_and_tidy() {
        assert_eq!(tidy_number("007"), "7");
        assert_eq!(tidy_number("000"), "0");
        assert_eq!(tidy_number("0.5"), "0.5");
        assert_eq!(tidy_number("#012A"), "12a");
        assert_eq!(tidy_number("1.0"), "1");
        let mut n = ["10", "1b", "-1", "2", "½", "1a", "1", "1.5", "0"];
        n.sort_by(|a, b| sort_value(a).total_cmp(&sort_value(b)));
        assert_eq!(n, ["-1", "0", "½", "1", "1a", "1b", "1.5", "2", "10"]);
        assert_eq!(key("The Sandman"), key("SANDMAN"));
        assert_eq!(key("Batman & Robin"), key("Batman and Robin"));
        assert_eq!(key("The"), "the");
    }
}
