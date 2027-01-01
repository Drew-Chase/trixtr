//! Matching the library's runs to those of the comic databases, and filling
//! in what they know: issue lists, dates, covers, credits.
//!
//! Matching only ever takes a run with the very same name whose years fit.
//! Anything less sure stays as its file names have it, for someone to fix.

use std::collections::BTreeMap;
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use tracing::{info, warn};

use super::lane::For;
use super::{Details, FoundIssue, FoundRun, Metadata};
use crate::comics::filename::{Kind, key, sort_value};
use crate::http_error::{Error, Result};
use crate::library::manage::{merge_run, upsert_issue};
use crate::library::store::{self, now, same_publisher, year_of};

/// Publishers of the English originals. The databases also list dozens of
/// translated editions under the same name.
pub const MAJOR: &[&str] = &[
    "DC Comics",
    "Marvel",
    "Image",
    "Dark Horse Comics",
    "IDW Publishing",
    "Boom! Studios",
    "Dynamite Entertainment",
    "Valiant",
    "Vertigo",
    "WildStorm",
    "Oni Press",
    "Archie Comics",
    "Top Cow",
    "AfterShock Comics",
    "Titan Comics",
    "Skybound",
    "Icon",
    "MAX",
    "Black Label",
    "Viz",
    "Kodansha Comics USA",
    "Yen Press",
    "Fantagraphics",
    "Mad Cave Studios",
    "Vault Comics",
    "Ablaze",
    "Rebellion",
    "Avatar Press",
    "Zenescope Entertainment",
    "Milestone",
    "DSTLRY",
    "Ahoy Comics",
];

/// What an unmatched comic says of itself.
#[derive(Debug, Clone, PartialEq)]
pub struct Unmatched {
    pub issue: i64,
    pub number: String,
    pub year: Option<i32>,
}

/// The run among `found` a comic is from, if one surely is.
pub fn pick<'a>(
    name: &str,
    publisher: Option<&str>,
    run_year: Option<i32>,
    comic: &Unmatched,
    found: &'a [FoundRun],
) -> Option<&'a FoundRun> {
    let wanted = key(name);
    let mut fits: Vec<&FoundRun> = found
        .iter()
        .filter(|f| key(&f.name) == wanted)
        .filter(|f| match (publisher, &f.publisher) {
            (Some(a), Some(b)) => same_publisher(a, b),
            _ => true,
        })
        .collect();
    // Translations share names and years with the originals
    let major = |f: &&FoundRun| {
        f.publisher
            .as_deref()
            .is_some_and(|p| MAJOR.iter().any(|m| same_publisher(m, p)))
    };
    if publisher.is_none() && fits.iter().any(major) {
        fits.retain(major);
    }
    if let Some(year) = run_year {
        let exact: Vec<&FoundRun> = fits
            .iter()
            .copied()
            .filter(|f| f.year == Some(year))
            .collect();
        if !exact.is_empty() {
            return single(exact);
        }
        // Cover dates run ahead, so a December start is often next year's
        fits.retain(|f| f.year.is_some_and(|y| y.abs_diff(year) == 1));
        return single(fits);
    }
    let Some(year) = comic.year else {
        return (fits.len() == 1).then(|| fits[0]);
    };
    let number = sort_value(&comic.number);
    fits.retain(|f| {
        // Long enough for this number, with room for zero and point issues
        f.year.is_some_and(|y| y <= year + 1)
            && f.issue_count.is_none_or(|n| number <= n as f64 + 3.0)
    });
    // A run that could not have reached this issue in its time is another's
    fits.retain(|f| number <= f64::from((year + 1 - f.year.unwrap_or(year)).max(1)) * 30.0);
    let latest = fits
        .iter()
        .filter_map(|f| f.year)
        .filter(|y| *y <= year)
        .max()
        .or_else(|| fits.iter().filter_map(|f| f.year).max())?;
    fits.retain(|f| f.year == Some(latest));
    single(fits)
}

fn single(mut fits: Vec<&FoundRun>) -> Option<&FoundRun> {
    if fits.len() > 1 {
        // A stray double entry has an issue or two; the real one has them all
        fits.sort_by_key(|f| std::cmp::Reverse(f.issue_count));
        let (a, b) = (
            fits[0].issue_count.unwrap_or(0),
            fits[1].issue_count.unwrap_or(0),
        );
        if a < 4 || a < b * 3 {
            return None;
        }
    }
    fits.first().copied()
}

/// SQL for a column's new value: `new`, unless someone wrote it by hand.
fn unless_edited(column: &str, new: &str) -> String {
    format!(
        "{column} = CASE WHEN instr(edited, ',{column},') THEN {column} ELSE COALESCE({new}, {column}) END"
    )
}

/// Make run `run` the one the database knows as `found`. Returns the run that
/// stays, as another here may have been it already.
pub fn apply_run(
    c: &Connection,
    run: i64,
    found: &FoundRun,
    by_hand: bool,
) -> rusqlite::Result<i64> {
    let other: Option<i64> = c
        .query_row(
            "SELECT id FROM runs WHERE source_id = ?1 AND id <> ?2",
            params![found.source_id, run],
            |r| r.get(0),
        )
        .optional()?;
    let run = match other {
        Some(other) => {
            merge_run(c, run, other)?;
            other
        }
        None => run,
    };
    c.execute(
        &format!(
            "UPDATE runs SET source_id = ?2, name = ?3, {}, {}, description = COALESCE(?6, description),
                issue_count = COALESCE(?7, issue_count), cover_url = COALESCE(?8, cover_url),
                ended = COALESCE(?9, ended), locked = MAX(locked, ?10), tried_at = ?11
             WHERE id = ?1",
            unless_edited("year", "?4"),
            unless_edited("publisher", "?5"),
        ),
        params![
            run, found.source_id, found.name, found.year, found.publisher, found.description,
            found.issue_count, found.cover_url, found.ended, by_hand, now()
        ],
    )?;
    c.execute(
        "UPDATE series SET publisher = COALESCE(publisher, ?2), description = CASE WHEN instr(edited, ',description,') THEN description ELSE COALESCE(description, ?3) END,
            name = CASE WHEN key = ?4 AND NOT instr(edited, ',name,') THEN ?5 ELSE name END
         WHERE id = (SELECT series_id FROM runs WHERE id = ?1)",
        params![run, found.publisher, found.description, key(&found.name), found.name],
    )?;
    Ok(run)
}

/// Put the database's issue list into run `run`.
pub fn apply_issues(c: &Connection, run: i64, found: &[FoundIssue]) -> rusqlite::Result<()> {
    for f in found {
        let id = upsert_issue(c, run, Kind::Issue, &f.number)?;
        // It may have been known by another number before
        c.execute(
            "UPDATE issues SET source_id = NULL WHERE source_id = ?1 AND id <> ?2",
            params![f.source_id, id],
        )?;
        c.execute(
            &format!(
                "UPDATE issues SET source_id = ?2, {}, {}, {}, {}, cover_url = COALESCE(?6, cover_url),
                    detailed_at = CASE WHEN source_id IS ?2 THEN detailed_at END
                 WHERE id = ?1",
                unless_edited("title", "?3"),
                unless_edited("cover_date", "?4"),
                unless_edited("store_date", "?5"),
                unless_edited("description", "?7"),
            ),
            params![id, f.source_id, f.title, f.cover_date, f.store_date, f.cover_url, f.description],
        )?;
    }
    // Comic Vine doesn't say when a run ended; a year of silence does
    let newest = found
        .iter()
        .filter_map(|f| f.store_date.as_deref().or(f.cover_date.as_deref()))
        .max();
    let year_ago = (chrono::Utc::now() - chrono::Duration::days(365))
        .format("%Y-%m-%d")
        .to_string();
    let over = newest.is_some_and(|d| d < year_ago.as_str());
    c.execute(
        "UPDATE runs SET refreshed_at = ?2, issue_count = MAX(COALESCE(issue_count, 0), ?3),
            ended = CASE WHEN source_id LIKE 'cv:%' THEN ?4 ELSE ended END WHERE id = ?1",
        params![run, now(), found.len() as i64, over],
    )?;
    Ok(())
}

pub fn apply_details(c: &Connection, issue: i64, d: &Details) -> rusqlite::Result<()> {
    c.execute(
        "UPDATE issues SET detailed_at = ?2,
            description = CASE WHEN instr(edited, ',description,') THEN description ELSE COALESCE(description, ?3) END
         WHERE id = ?1",
        params![issue, now(), d.description],
    )?;
    if !d.credits.is_empty() {
        c.execute("DELETE FROM credits WHERE issue_id = ?1", [issue])?;
    }
    for (name, role) in &d.credits {
        store::credit(c, issue, name, role)?;
    }
    for (kind, name) in &d.tags {
        store::tag(c, issue, kind, name)?;
    }
    Ok(())
}

struct RunToMatch {
    id: i64,
    series_id: i64,
    series: String,
    year: Option<i32>,
    publisher: Option<String>,
    issues: Vec<Unmatched>,
    /// Comic Vine's issue number a tagger left in one of its files.
    tagged: Option<u64>,
}

impl Metadata {
    async fn next_unmatched(&self) -> Result<Option<RunToMatch>> {
        self.db
            .read(|c| {
                let run = c
                    .query_row(
                        "SELECT r.id, r.series_id, s.name, r.year, COALESCE(r.publisher, s.publisher)
                         FROM runs r JOIN series s ON s.id = r.series_id
                         WHERE r.source_id IS NULL AND r.books = 0 AND r.locked = 0 AND COALESCE(r.tried_at, 0) < ?1
                           AND EXISTS (SELECT 1 FROM issues i JOIN files f ON f.issue_id = i.id WHERE i.run_id = r.id AND i.kind = 'issue')
                         ORDER BY r.tried_at IS NOT NULL, r.id LIMIT 1",
                        [now() - 30 * super::DAY],
                        |r| {
                            Ok(RunToMatch {
                                id: r.get(0)?,
                                series_id: r.get(1)?,
                                series: r.get(2)?,
                                year: r.get(3)?,
                                publisher: r.get(4)?,
                                issues: Vec::new(),
                                tagged: None,
                            })
                        },
                    )
                    .optional()?;
                let Some(mut run) = run else { return Ok(None) };
                let rows: Vec<(Unmatched, String)> = c
                    .prepare(
                        "SELECT i.id, i.number, i.cover_date, f.parsed FROM issues i JOIN files f ON f.issue_id = i.id
                         WHERE i.run_id = ?1 AND i.kind = 'issue' GROUP BY i.id ORDER BY i.sort",
                    )?
                    .query_map([run.id], |r| {
                        let date: Option<String> = r.get(2)?;
                        Ok((
                            Unmatched {
                                issue: r.get(0)?,
                                number: r.get(1)?,
                                year: date.as_deref().and_then(year_of),
                            },
                            r.get(3)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                for (comic, parsed) in rows {
                    if run.tagged.is_none() {
                        run.tagged = serde_json::from_str::<serde_json::Value>(&parsed)
                            .ok()
                            .and_then(|v| v[1]["comicvine_issue"].as_u64());
                    }
                    run.issues.push(comic);
                }
                Ok(Some(run))
            })
            .await
    }

    /// Match one run. Returns how many runs its issues turned out to be from.
    async fn match_run(&self, run: &RunToMatch, who: For) -> Result<usize> {
        // A tagged file settles it, when its run's year is known to fit
        if let Some(n) = run.tagged
            && self.sources().contains(&super::Source::ComicVine)
            && let Ok(d) = self.details(&format!("cv:{n}"), who).await
            && let Some(source) = d.run
        {
            let found = self.run(&source, 30 * super::DAY, who).await?;
            if run.year.is_none() || found.year.is_none_or(|y| Some(y) == run.year) {
                self.adopt(run.id, found, false, who).await?;
                return Ok(1);
            }
        }
        let mut picked: BTreeMap<String, (FoundRun, Vec<i64>)> = BTreeMap::new();
        for source in self.sources() {
            let found = self.find_runs(source, &run.series, who).await?;
            if run.year.is_some() {
                let first = run.issues.first().cloned().unwrap_or(Unmatched {
                    issue: 0,
                    number: "1".into(),
                    year: None,
                });
                if let Some(f) = pick(
                    &run.series,
                    run.publisher.as_deref(),
                    run.year,
                    &first,
                    &found,
                ) {
                    let all = run.issues.iter().map(|i| i.issue).collect();
                    picked.insert(f.source_id.clone(), (f.clone(), all));
                }
            } else {
                for comic in &run.issues {
                    if let Some(f) =
                        pick(&run.series, run.publisher.as_deref(), None, comic, &found)
                    {
                        picked
                            .entry(f.source_id.clone())
                            .or_insert_with(|| (f.clone(), Vec::new()))
                            .1
                            .push(comic.issue);
                    }
                }
            }
            if !picked.is_empty() {
                break;
            }
        }
        let n = picked.len();
        let everything = n == 1 && picked.values().all(|(_, i)| i.len() == run.issues.len());
        for (_, (found, issues)) in picked {
            if everything {
                self.adopt(run.id, found, false, who).await?;
                break;
            }
            // Issues of several runs were thrown together: give each its own
            let (series, name) = (run.series_id, found.name.clone());
            let (year, source) = (found.year, found.source_id.clone());
            let id = self
                .db
                .write(move |c| {
                    let tx = c.transaction()?;
                    let known: Option<i64> = tx
                        .query_row("SELECT id FROM runs WHERE source_id = ?1", [&source], |r| {
                            r.get(0)
                        })
                        .optional()?;
                    let id = match known {
                        Some(id) => id,
                        None => store::make_run(&tx, series, &name, year, false)?,
                    };
                    for issue in issues {
                        let number: Option<String> = tx
                            .query_row("SELECT number FROM issues WHERE id = ?1", [issue], |r| {
                                r.get(0)
                            })
                            .optional()?;
                        if let Some(number) = number {
                            let to = upsert_issue(&tx, id, Kind::Issue, &number)?;
                            store::merge_issue(&tx, issue, to)?;
                        }
                    }
                    store::prune(&tx)?;
                    tx.commit()?;
                    Ok(id)
                })
                .await?;
            self.adopt(id, found, false, who).await?;
        }
        Ok(n)
    }

    /// Give a run its match, with every issue the database lists.
    pub async fn adopt(&self, run: i64, found: FoundRun, by_hand: bool, who: For) -> Result<i64> {
        let issues = self.issues(&found.source_id, super::DAY, who).await?;
        self.db
            .write(move |c| {
                let tx = c.transaction()?;
                let run = apply_run(&tx, run, &found, by_hand)?;
                apply_issues(&tx, run, &issues)?;
                store::prune(&tx)?;
                tx.commit()?;
                Ok(run)
            })
            .await
    }

    /// Read a matched run's issue list again.
    pub async fn refresh(&self, run: i64, who: For) -> Result<()> {
        let source: Option<String> = self
            .db
            .read(move |c| {
                c.query_row("SELECT source_id FROM runs WHERE id = ?1", [run], |r| {
                    r.get(0)
                })
                .optional()
                .map(Option::flatten)
            })
            .await?;
        let Some(source) = source else {
            return Err(Error::BadRequest("This run isn't matched yet".into()));
        };
        let found = self.run(&source, 3600, who).await?;
        let issues = self.issues(&source, 3600, who).await?;
        self.db
            .write(move |c| {
                let tx = c.transaction()?;
                let run = apply_run(&tx, run, &found, false)?;
                apply_issues(&tx, run, &issues)?;
                tx.commit()
            })
            .await
    }

    /// Runs whose issue list is due: followed ones twice a day, others that
    /// still come out weekly.
    async fn due(&self) -> Result<Option<i64>> {
        self.db
            .read(|c| {
                c.query_row(
                    "SELECT r.id FROM runs r LEFT JOIN follows f ON f.run_id = r.id WHERE r.source_id IS NOT NULL
                       AND COALESCE(r.refreshed_at, 0) < CASE WHEN f.run_id IS NOT NULL THEN ?1 WHEN r.ended THEN ?3 ELSE ?2 END
                     ORDER BY f.run_id IS NULL, r.refreshed_at LIMIT 1",
                    params![now() - super::DAY / 2, now() - 7 * super::DAY, now() - 120 * super::DAY],
                    |r| r.get(0),
                )
                .optional()
            })
            .await
    }

    /// The next owned issue without credits.
    async fn undetailed(&self) -> Result<Option<(i64, String)>> {
        self.db
            .read(|c| {
                c.query_row(
                    "SELECT i.id, i.source_id FROM issues i JOIN files f ON f.issue_id = i.id
                     WHERE i.detailed_at IS NULL AND i.source_id IS NOT NULL ORDER BY f.added_at DESC, i.sort LIMIT 1",
                    [],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
            })
            .await
    }

    async fn detail(&self, issue: i64, source: &str, who: For) -> Result<()> {
        let d = match self.details(source, who).await {
            Ok(d) => d,
            // Gone there; not asked for again
            Err(Error::NotFound(_)) => Details::default(),
            Err(e) => return Err(e),
        };
        self.db
            .write(move |c| {
                let tx = c.transaction()?;
                apply_details(&tx, issue, &d)?;
                tx.commit()
            })
            .await
    }

    /// Do everything there is to do until done or a limit is reached.
    pub async fn work(&self) -> Result<()> {
        // Something failing over and over must not ask the services forever
        let mut failures = 0;
        while let Some(run) = self.next_unmatched().await? {
            let id = run.id;
            let result = self.match_run(&run, For::Background).await;
            match result {
                Ok(0) => info!("No sure match for {} ({:?})", run.series, run.year),
                Ok(_) => info!("Matched {}", run.series),
                Err(e @ (Error::TooManyRequests(_) | Error::UpstreamError(_))) => {
                    failures += 1;
                    if failures >= 3 || matches!(e, Error::TooManyRequests(_)) {
                        return Err(e);
                    }
                    warn!("Matching {} failed: {e}", run.series);
                }
                Err(e) => warn!("Matching {} failed: {e}", run.series),
            }
            self.db
                .write(move |c| {
                    c.execute("UPDATE runs SET tried_at = ?2 WHERE id = ?1", [id, now()])
                        .map(|_| ())
                })
                .await?;
        }
        while let Some(run) = self.due().await? {
            match self.refresh(run, For::Background).await {
                Ok(()) => {}
                Err(Error::NotFound(_)) => {
                    self.db
                        .write(move |c| {
                            c.execute(
                                "UPDATE runs SET refreshed_at = ?2 WHERE id = ?1",
                                [run, now()],
                            )
                            .map(|_| ())
                        })
                        .await?;
                }
                Err(e) => return Err(e),
            }
        }
        while let Some((issue, source)) = self.undetailed().await? {
            self.detail(issue, &source, For::Background).await?;
        }
        Ok(())
    }

    pub async fn run_matching(self) {
        let task = crate::tasks::register(
            "metadata",
            "Comic details",
            "Matches new comics with Comic Vine and Metron, and keeps series up to date",
            true,
        );
        let mut scanned = self.library.scanned.subscribe();
        loop {
            let off = self.sources().is_empty();
            task.set_off(off);
            tokio::select! {
                _ = task.wait(Duration::from_secs(1800)) => {}
                r = scanned.changed() => if r.is_err() { return },
            }
            if self.sources().is_empty() {
                continue;
            }
            let mut run = task.start();
            match self.work().await {
                Ok(()) => {}
                // Not a fault: the rest goes on later
                Err(Error::TooManyRequests(e)) => task.note(e),
                Err(e) => run.fail(e),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::{Temp, write_cbz};
    use crate::library::tests::library;
    use crate::metadata::{DAY, Source};
    use serde_json::json;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn found(id: &str, name: &str, year: i32, publisher: &str, count: i64) -> FoundRun {
        FoundRun {
            source_id: id.into(),
            name: name.into(),
            year: Some(year),
            publisher: Some(publisher.into()),
            issue_count: Some(count),
            ..Default::default()
        }
    }

    #[test]
    fn picks_the_run_whose_years_fit() {
        let all = [
            found("cv:1", "Batman", 1940, "DC Comics", 716),
            found("cv:2", "Batman", 2011, "DC Comics", 52),
            found("cv:3", "Batman", 2016, "DC Comics", 160),
            found("cv:4", "Batman", 2016, "Panini Verlag", 80),
            found("cv:5", "Batman: The Dark Knight", 2011, "DC Comics", 29),
        ];
        let comic = |number: &str, year| Unmatched {
            issue: 1,
            number: number.into(),
            year,
        };
        let id =
            |run, c: &Unmatched| pick("batman", None, run, c, &all).map(|f| f.source_id.as_str());
        assert_eq!(id(None, &comic("50", Some(2018))), Some("cv:3"));
        assert_eq!(
            id(None, &comic("50", Some(2016))),
            Some("cv:2"),
            "the new run wasn't that far"
        );
        assert_eq!(id(None, &comic("404", Some(1987))), Some("cv:1"));
        assert_eq!(id(Some(2011), &comic("1", None)), Some("cv:2"));
        assert_eq!(id(None, &comic("1", None)), None, "could be any of them");
        assert_eq!(id(Some(1999), &comic("1", None)), None);
    }

    async fn service(t: &Temp, server: &MockServer) -> (Metadata, i64) {
        let (lib, id) = library(t).await;
        lib.config.write().unwrap().metadata.comicvine_key = "test".into();
        (
            Metadata::at(
                lib.config.clone(),
                lib.db.clone(),
                lib,
                &server.uri(),
                &server.uri(),
            ),
            id,
        )
    }

    #[actix_web::test]
    async fn matching_sorts_issues_into_their_runs() {
        let t = Temp::new();
        let server = MockServer::start().await;
        let ok = |results: serde_json::Value| {
            let n = results.as_array().map_or(1, Vec::len);
            ResponseTemplate::new(200).set_body_json(json!({
                "status_code": 1, "error": "OK", "number_of_total_results": n, "results": results
            }))
        };
        let volume = |id: u32, year: &str, n: u32| {
            json!({ "id": id, "name": "Batman", "start_year": year, "count_of_issues": n,
                    "publisher": { "name": "DC Comics" }, "description": "<p>The Bat.</p>" })
        };
        Mock::given(path("/volumes/"))
            .respond_with(ok(json!([volume(2, "2011", 52), volume(3, "2016", 160)])))
            .expect(1)
            .mount(&server)
            .await;
        for (volume, first, year) in [(2, 200, "2011"), (3, 300, "2016")] {
            Mock::given(path("/issues/"))
                .and(query_param("filter", format!("volume:{volume}")))
                .respond_with(ok(json!((1..=3)
                    .map(|n| json!({ "id": first + n, "issue_number": n.to_string(), "name": format!("Part {n}"),
                                     "cover_date": format!("{year}-0{n}-01") }))
                    .collect::<Vec<_>>())))
                .mount(&server)
                .await;
        }
        Mock::given(method("GET"))
            .and(path("/issue/4000-201/"))
            .respond_with(ok(json!({ "id": 201, "volume": { "id": 2 },
                "person_credits": [{ "name": "Pat Example", "role": "writer" }] })))
            .mount(&server)
            .await;
        let (meta, id) = service(&t, &server).await;
        for name in [
            "batman 001 (2011)",
            "batman 002 (2016)",
            "batman 003 (2016)",
        ] {
            write_cbz(&t.0.join(format!("comics/{name}.cbz")), 2, None);
        }
        meta.library.scan(id).await.unwrap();
        // Two of the issues' details are not to be had
        meta.work().await.unwrap();
        let rows: Vec<(String, Option<i32>, String, i64, String)> = meta
            .db
            .read(|c| {
                c.prepare(
                    "SELECT s.name, r.year, i.number, COUNT(f.id), i.title FROM issues i JOIN runs r ON r.id = i.run_id
                     JOIN series s ON s.id = r.series_id LEFT JOIN files f ON f.issue_id = i.id GROUP BY i.id ORDER BY r.year, i.sort",
                )?
                .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?
                .collect()
            })
            .await
            .unwrap();
        let brief: Vec<String> = rows
            .iter()
            .map(|r| format!("{} {} {} {} {}", r.0, r.1.unwrap(), r.2, r.3, r.4))
            .collect();
        assert_eq!(
            brief,
            [
                "Batman 2011 1 1 Part 1",
                "Batman 2011 2 0 Part 2",
                "Batman 2011 3 0 Part 3",
                "Batman 2016 1 0 Part 1",
                "Batman 2016 2 1 Part 2",
                "Batman 2016 3 1 Part 3",
            ]
        );
        let writers: i64 = meta
            .db
            .read(|c| {
                c.query_row(
                    "SELECT COUNT(*) FROM credits WHERE role = 'Writer'",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(writers, 1);

        // What someone wrote stays when the run is read again
        meta.db
            .write(|c| {
                c.execute_batch(
                    "UPDATE issues SET title = 'Mine', edited = ',title,' WHERE source_id = 'cv:301';
                     UPDATE issues SET title = 'Old' WHERE source_id = 'cv:302';
                     UPDATE runs SET year = 2015, edited = ',year,' WHERE source_id = 'cv:3';",
                )
            })
            .await
            .unwrap();
        Mock::given(path("/volume/4050-3/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "status_code": 1, "results": volume(3, "2016", 160) })),
            )
            .mount(&server)
            .await;
        let run: i64 = meta
            .db
            .read(|c| {
                c.query_row("SELECT id FROM runs WHERE source_id = 'cv:3'", [], |r| {
                    r.get(0)
                })
            })
            .await
            .unwrap();
        meta.refresh(run, For::Person).await.unwrap();
        let kept: Vec<(String, i32)> = meta
            .db
            .read(|c| {
                c.prepare("SELECT i.title, r.year FROM issues i JOIN runs r ON r.id = i.run_id WHERE i.source_id IN ('cv:301', 'cv:302') ORDER BY i.sort")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .await
            .unwrap();
        assert_eq!(
            kept,
            [("Mine".to_string(), 2015), ("Part 2".to_string(), 2015)]
        );

        // A file that comes later goes straight to its run
        write_cbz(&t.0.join("comics/batman 002 (2011).cbz"), 2, None);
        meta.library.scan(id).await.unwrap();
        let year: Option<i32> = meta
            .db
            .read(|c| {
                c.query_row(
                    "SELECT r.year FROM files f JOIN issues i ON i.id = f.issue_id JOIN runs r ON r.id = i.run_id WHERE f.path LIKE '%002 (2011)%'",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        assert_eq!(year, Some(2011));
    }

    #[actix_web::test]
    async fn searching_looks_past_punctuation() {
        let t = Temp::new();
        let server = MockServer::start().await;
        let ok = |results: serde_json::Value| {
            ResponseTemplate::new(200).set_body_json(json!({
                "status_code": 1, "number_of_total_results": 3, "results": results
            }))
        };
        // Its filters take the name to the letter
        Mock::given(path("/volumes/"))
            .respond_with(ok(json!([])))
            .mount(&server)
            .await;
        Mock::given(path("/search/"))
            .and(query_param("resources", "volume"))
            .respond_with(ok(json!([
                { "id": 1, "name": "Batman: Off-World", "start_year": "2024", "count_of_issues": 6 },
                { "id": 2, "name": "World's Finest", "start_year": "2022", "count_of_issues": 30 },
                { "id": 3, "name": "Batman", "start_year": "2016", "count_of_issues": 160 }
            ])))
            .mount(&server)
            .await;
        let (meta, _) = service(&t, &server).await;
        let source = super::super::Source::ComicVine;
        for text in [
            "Batman Off World",
            "batman: off-world",
            "offworld",
            "Batman off",
        ] {
            let found = meta.search_runs(source, text, For::Person).await.unwrap();
            let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
            assert_eq!(names, ["Batman: Off-World"], "{text}");
        }
        // Nothing has all the words, so what it has is shown
        let found = meta
            .search_runs(source, "Batman Off Planet", For::Person)
            .await
            .unwrap();
        assert_eq!(found.len(), 3);
        // Comics named without the colon are matched as well
        let found = meta
            .find_runs(source, "Batman Off World", For::Background)
            .await
            .unwrap();
        assert_eq!(found[0].source_id, "cv:1");
    }

    #[actix_web::test]
    async fn a_limit_or_a_bad_key_says_so_without_the_key() {
        let t = Temp::new();
        let server = MockServer::start().await;
        Mock::given(path("/volumes/"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!({ "status_code": 100, "error": "Invalid API Key" })),
            )
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(path("/volumes/"))
            .respond_with(ResponseTemplate::new(420))
            .expect(1)
            .mount(&server)
            .await;
        let (meta, _) = service(&t, &server).await;
        let ask = || meta.find_runs(super::super::Source::ComicVine, "Saga", For::Person);
        let e = ask().await.unwrap_err().to_string();
        assert!(e.contains("API key") && !e.contains("test"), "{e}");
        assert!(matches!(ask().await, Err(Error::TooManyRequests(_))));
        // Not even asked while it lasts
        assert!(matches!(ask().await, Err(Error::TooManyRequests(_))));
    }

    #[actix_web::test]
    async fn metron_has_runs_issues_and_credits() {
        let t = Temp::new();
        let server = MockServer::start().await;
        let (meta, _) = service(&t, &server).await;
        {
            let mut config = meta.library.config.write().unwrap();
            config.metadata.comicvine_key.clear();
            config.metadata.metron_username = "reader".into();
            config.metadata.metron_password = "test".into();
        }
        assert_eq!(meta.sources(), [Source::Metron]);
        let series = json!({ "id": 9, "name": "Saga", "year_began": 2012, "issue_count": 3, "status": "Completed",
                             "publisher": { "id": 1, "name": "Image Comics" }, "desc": "Two families." });
        // Only with the name and password
        let get =
            |at: &str| Mock::given(path(at)).and(wiremock::matchers::basic_auth("reader", "test"));
        get("/series/")
            .and(query_param("name", "saga"))
            .respond_with(ResponseTemplate::new(200).set_body_json(
                json!({ "count": 1, "next": null, "results": [{ "id": 9, "series": "Saga (2012)", "year_began": 2012, "issue_count": 3 }] }),
            ))
            .mount(&server)
            .await;
        get("/series/9/")
            .respond_with(ResponseTemplate::new(200).set_body_json(&series))
            .mount(&server)
            .await;
        for (page, next, numbers) in [("1", Some("more"), vec![1, 2]), ("2", None, vec![3])] {
            let list: Vec<_> = numbers
                .into_iter()
                .map(|n| json!({ "id": 100 + n, "number": n.to_string(), "issue": format!("Saga (2012) #{n}"), "store_date": format!("2012-0{n}-14") }))
                .collect();
            get("/issue/")
                .and(query_param("series_id", "9"))
                .and(query_param("page", page))
                .respond_with(
                    ResponseTemplate::new(200)
                        .set_body_json(json!({ "count": 3, "next": next, "results": list })),
                )
                .mount(&server)
                .await;
        }
        get("/issue/101/")
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "id": 101, "series": series, "desc": "It begins.",
                "credits": [{ "creator": "Fiona Staples", "role": [{ "name": "Artist" }] }],
                "characters": [{ "name": "Marko" }], "arcs": []
            })))
            .mount(&server)
            .await;

        let hits = meta
            .search_runs(Source::Metron, "saga", For::Person)
            .await
            .unwrap();
        assert_eq!((hits.len(), hits[0].name.as_str()), (1, "Saga"));
        let run = meta
            .run(&hits[0].source_id, DAY, For::Person)
            .await
            .unwrap();
        assert_eq!(
            (run.publisher.as_deref(), run.ended),
            (Some("Image Comics"), Some(true))
        );
        let issues = meta.issues(&run.source_id, DAY, For::Person).await.unwrap();
        let numbers: Vec<&str> = issues.iter().map(|i| i.number.as_str()).collect();
        assert_eq!(numbers, ["1", "2", "3"], "both pages");
        let d = meta
            .details(&issues[0].source_id, For::Person)
            .await
            .unwrap();
        assert_eq!(d.run.as_deref(), Some("metron:9"));
        assert_eq!(d.credits, [("Fiona Staples".into(), "Artist".into())]);
        assert!(d.tags.contains(&("character", "Marko".into())));
    }
}
