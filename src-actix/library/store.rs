//! Where a comic belongs: its series, run and issue rows, found or made.

use rusqlite::{Connection, OptionalExtension, params};

use crate::comics::filename::{Kind, Parsed, capitalized, key, sort_value, tidy_number};
use crate::comics::info::ComicInfo;

pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

/// The year a stored date ("2018", "2018-06-20") starts with.
pub fn year_of(date: &str) -> Option<i32> {
    date.get(..4)?.parse().ok()
}

/// Publishers go by several names: "DC" and "DC Comics" are one.
fn publisher_key(name: &str) -> String {
    let k = key(name);
    for end in [
        "comics",
        "publishing",
        "entertainment",
        "studios",
        "press",
        "media",
    ] {
        if let Some(short) = k.strip_suffix(end)
            && !short.is_empty()
        {
            return short.to_string();
        }
    }
    k
}

pub fn same_publisher(a: &str, b: &str) -> bool {
    publisher_key(a) == publisher_key(b)
}

/// The series of that name, made when there is none. Two publishers' series
/// with one name are kept apart.
pub fn series(c: &Connection, name: &str, publisher: Option<&str>) -> rusqlite::Result<i64> {
    let name = if name.trim().is_empty() {
        "Unknown"
    } else {
        name.trim()
    };
    let k = key(name);
    let name = &capitalized(name);
    let alias: Option<i64> = c
        .query_row(
            "SELECT series_id FROM series_aliases WHERE key = ?1",
            [&k],
            |r| r.get(0),
        )
        .optional()?;
    if let Some(id) = alias {
        return Ok(id);
    }
    let found: Vec<(i64, Option<String>)> = c
        .prepare("SELECT id, publisher FROM series WHERE key = ?1 ORDER BY id")?
        .query_map([&k], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let fits = found.iter().find(|(_, theirs)| match (publisher, theirs) {
        (Some(ours), Some(theirs)) => same_publisher(ours, theirs),
        _ => true,
    });
    if let Some((id, theirs)) = fits {
        if theirs.is_none() && publisher.is_some() {
            c.execute(
                "UPDATE series SET publisher = ?2 WHERE id = ?1",
                params![id, publisher],
            )?;
        }
        return Ok(*id);
    }
    c.query_row(
        "INSERT INTO series (name, key, publisher, created_at) VALUES (?1, ?2, ?3, ?4) RETURNING id",
        params![name, k, publisher, now()],
        |r| r.get(0),
    )
}

pub fn make_run(
    c: &Connection,
    series_id: i64,
    name: &str,
    year: Option<i32>,
    books: bool,
) -> rusqlite::Result<i64> {
    c.query_row(
        "INSERT INTO runs (series_id, name, year, books, created_at) VALUES (?1, ?2, ?3, ?4, ?5) RETURNING id",
        params![series_id, name, year, books, now()],
        |r| r.get(0),
    )
}

/// The run of a series an issue is in, as well as its name tells.
fn run(c: &Connection, series_id: i64, p: &Parsed, number: &str) -> rusqlite::Result<i64> {
    let books = p.kind == Kind::Collected;
    let runs: Vec<(i64, Option<i32>, bool)> = c
        .prepare(
            "SELECT id, year, source_id IS NOT NULL FROM runs WHERE series_id = ?1 AND books = ?2
             ORDER BY year IS NULL, year DESC, id",
        )?
        .query_map(params![series_id, books], |r| {
            Ok((r.get(0)?, r.get(1)?, r.get(2)?))
        })?
        .collect::<rusqlite::Result<_>>()?;
    let name: String = c.query_row("SELECT name FROM series WHERE id = ?1", [series_id], |r| {
        r.get(0)
    })?;
    if books {
        return match runs.first() {
            Some((id, ..)) => Ok(*id),
            None => make_run(c, series_id, &name, None, true),
        };
    }
    if let Some(year) = p.run_year {
        if let Some((id, ..)) = runs.iter().find(|(_, y, _)| *y == Some(year)) {
            return Ok(*id);
        }
        return make_run(c, series_id, &name, Some(year), false);
    }
    for (id, run_year, known) in &runs {
        // A run can't hold an issue from before it started
        if let (Some(started), Some(year)) = (run_year, p.year)
            && *started > year
        {
            continue;
        }
        let there: Option<Option<String>> = c
            .query_row(
                "SELECT cover_date FROM issues WHERE run_id = ?1 AND kind = ?2 AND number = ?3",
                params![id, p.kind.as_str(), number],
                |r| r.get(0),
            )
            .optional()?;
        let fits = match there {
            // Batman 1 of 2011 and Batman 1 of 2016 are different comics
            Some(date) => match (date.as_deref().and_then(year_of), p.year) {
                (Some(a), Some(b)) => a.abs_diff(b) <= 1,
                _ => true,
            },
            // The source listed every issue, and this isn't one
            None => !known,
        };
        if fits {
            return Ok(*id);
        }
    }
    make_run(c, series_id, &name, None, false)
}

/// Find or make the issue a file is, and fill in what the file knows.
pub fn place(c: &Connection, p: &Parsed, info: Option<&ComicInfo>) -> rusqlite::Result<i64> {
    // Someone tagged it with its exact issue, and that one is known here
    if let Some(cv) = info.and_then(|i| i.comicvine_issue) {
        let known = c
            .query_row(
                "SELECT id FROM issues WHERE source_id = ?1",
                [format!("cv:{cv}")],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(id) = known {
            return Ok(id);
        }
    }
    let series_id = series(c, &p.series, p.publisher.as_deref())?;
    let number = match (&p.number, p.kind) {
        (Some(n), _) => tidy_number(n),
        (None, Kind::Collected | Kind::Special) => p
            .title
            .clone()
            .or(p.year.map(|y| y.to_string()))
            .unwrap_or_else(|| "1".into()),
        (None, _) => "1".into(),
    };
    let run_id = run(c, series_id, p, &number)?;
    let date = info
        .and_then(|i| i.date.clone())
        .or(p.year.map(|y| y.to_string()));
    let id: i64 = c.query_row(
        "INSERT INTO issues (run_id, kind, number, sort, title, cover_date, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT (run_id, kind, number) DO UPDATE SET
            title = COALESCE(title, excluded.title),
            cover_date = COALESCE(cover_date, excluded.cover_date)
         RETURNING id",
        params![
            run_id,
            p.kind.as_str(),
            number,
            sort_value(&number),
            p.title,
            date,
            now()
        ],
        |r| r.get(0),
    )?;
    if let Some(info) = info {
        c.execute(
            "UPDATE issues SET description = COALESCE(description, ?2) WHERE id = ?1",
            params![id, info.summary],
        )?;
        if info.right_to_left {
            c.execute(
                "UPDATE series SET right_to_left = 1 WHERE id = ?1",
                [series_id],
            )?;
        }
        for (name, role) in &info.credits {
            credit(c, id, name, role)?;
        }
        for (kind, names) in [
            ("genre", &info.genres),
            ("character", &info.characters),
            ("arc", &info.arcs),
        ] {
            for name in names {
                tag(c, id, kind, name)?;
            }
        }
    }
    Ok(id)
}

pub fn credit(c: &Connection, issue_id: i64, name: &str, role: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO people (name) VALUES (?1) ON CONFLICT DO NOTHING",
        [name],
    )?;
    c.execute(
        "INSERT INTO credits (issue_id, person_id, role)
         SELECT ?1, id, ?3 FROM people WHERE name = ?2 ON CONFLICT DO NOTHING",
        params![issue_id, name, role],
    )?;
    Ok(())
}

pub fn tag(c: &Connection, issue_id: i64, kind: &str, name: &str) -> rusqlite::Result<()> {
    c.execute(
        "INSERT INTO tags (kind, name) VALUES (?1, ?2) ON CONFLICT DO NOTHING",
        [kind, name],
    )?;
    c.execute(
        "INSERT INTO issue_tags (issue_id, tag_id)
         SELECT ?1, id FROM tags WHERE kind = ?2 AND name = ?3 ON CONFLICT DO NOTHING",
        params![issue_id, kind, name],
    )?;
    Ok(())
}

/// Move what belongs to issue `from` over to `to`, then drop `from`. The
/// furthest progress of each person is kept.
pub fn merge_issue(c: &Connection, from: i64, to: i64) -> rusqlite::Result<()> {
    if from == to {
        return Ok(());
    }
    c.execute(
        "UPDATE files SET issue_id = ?2 WHERE issue_id = ?1",
        [from, to],
    )?;
    c.execute(
        "UPDATE imports SET issue_id = ?2 WHERE issue_id = ?1",
        [from, to],
    )?;
    c.execute(
        "INSERT INTO progress (user_id, issue_id, page, panel, pages, finished, hidden, updated_at)
         SELECT user_id, ?2, page, panel, pages, finished, hidden, updated_at FROM progress WHERE issue_id = ?1
         ON CONFLICT (user_id, issue_id) DO UPDATE SET
            page = excluded.page, panel = excluded.panel, pages = excluded.pages,
            finished = excluded.finished, hidden = excluded.hidden, updated_at = excluded.updated_at
         WHERE excluded.updated_at > updated_at",
        [from, to],
    )?;
    c.execute(
        "INSERT OR IGNORE INTO credits SELECT ?2, person_id, role FROM credits WHERE issue_id = ?1",
        [from, to],
    )?;
    c.execute(
        "INSERT OR IGNORE INTO issue_tags SELECT ?2, tag_id FROM issue_tags WHERE issue_id = ?1",
        [from, to],
    )?;
    c.execute("DELETE FROM issues WHERE id = ?1", [from])?;
    Ok(())
}

/// Drop issues, runs and series that nothing is left of: no file, no known
/// source, nobody following them and nothing read.
pub fn prune(c: &Connection) -> rusqlite::Result<()> {
    c.execute_batch(
        "DELETE FROM issues WHERE source_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM files WHERE issue_id = issues.id)
            AND NOT EXISTS (SELECT 1 FROM progress WHERE issue_id = issues.id)
            AND NOT EXISTS (SELECT 1 FROM wanted WHERE issue_id = issues.id);
         DELETE FROM runs WHERE NOT EXISTS (SELECT 1 FROM issues WHERE run_id = runs.id)
            AND NOT EXISTS (SELECT 1 FROM follows WHERE run_id = runs.id)
            AND (source_id IS NULL OR refreshed_at IS NOT NULL);
         DELETE FROM series WHERE NOT EXISTS (SELECT 1 FROM runs WHERE series_id = series.id);",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::filename::parse_name;

    pub fn db() -> Connection {
        let mut c = Connection::open_in_memory().unwrap();
        crate::db::migrations::run(&mut c).unwrap();
        c
    }

    fn put(c: &Connection, name: &str) -> (i64, i64) {
        let id = place(c, &parse_name(name), None).unwrap();
        c.query_row("SELECT id, run_id FROM issues WHERE id = ?1", [id], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })
        .unwrap()
    }

    fn count(c: &Connection, table: &str) -> i64 {
        c.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r.get(0))
            .unwrap()
    }

    #[test]
    fn issues_group_into_runs_of_a_series() {
        let c = db();
        let a = put(&c, "Batman 001 (2011)");
        let b = put(&c, "Batman 002 (2011)");
        assert_eq!(a.1, b.1);
        assert_eq!(put(&c, "The Batman #1 (2011)"), a, "the same comic again");
        // Another number one, years later, is another run
        let later = put(&c, "Batman 001 (2016)");
        assert_ne!(later.1, a.1);
        let annual = put(&c, "Batman Annual 001 (2012)");
        assert_eq!(annual.1, a.1, "{annual:?}");
        assert_ne!(annual.0, a.0);
        assert_eq!(count(&c, "series"), 1);

        // A book sits apart and never stands in for an issue
        let book = put(&c, "Batman Vol. 1 (2012)");
        assert!(book.1 != a.1 && book.1 != later.1);
        // A year in the name's own place makes the run sure
        let sure = put(&c, "Batman (2016) #002 (2016)");
        let year: Option<i32> = c
            .query_row("SELECT year FROM runs WHERE id = ?1", [sure.1], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(year, Some(2016));
    }

    #[test]
    fn publishers_keep_same_names_apart() {
        let c = db();
        let marvel = series(&c, "Thor", Some("Marvel")).unwrap();
        assert_eq!(series(&c, "Thor", Some("Marvel Comics")).unwrap(), marvel);
        assert_eq!(series(&c, "thor", None).unwrap(), marvel);
        assert_ne!(series(&c, "Thor", Some("Other House")).unwrap(), marvel);
    }

    #[test]
    fn merging_keeps_files_and_the_latest_progress() {
        let c = db();
        let (a, b) = (put(&c, "Saga 1").0, put(&c, "Sagaa 1").0);
        c.execute_batch(&format!(
            "INSERT INTO users (id, name, password_hash, created_at) VALUES (1, 'a', '', 0);
             INSERT INTO progress (user_id, issue_id, page, updated_at) VALUES (1, {a}, 9, 20), (1, {b}, 3, 10);"
        ))
        .unwrap();
        merge_issue(&c, a, b).unwrap();
        let page: i64 = c
            .query_row("SELECT page FROM progress WHERE issue_id = ?1", [b], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(page, 9);
        prune(&c).unwrap();
        assert_eq!(
            (count(&c, "issues"), count(&c, "series")),
            (1, 1),
            "what was read stays"
        );
    }
}
