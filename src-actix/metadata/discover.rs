//! What to read next, for the home page: comics that just came out, new
//! series, what is coming, and what the big publishers have. Made from Comic
//! Vine's release dates twice a day and kept, so the page never waits for it.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::time::Duration;

use actix_web::{HttpRequest, HttpResponse, get, web};
use chrono::{Days, NaiveDate};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tracing::warn;

use super::lane::For;
use super::matching::MAJOR;
use super::{DAY, FoundRun, Metadata, Source, comicvine};
use crate::http_error::{Error, Result};
use crate::library::store::{now, same_publisher};
use crate::users;

const KEY: &str = "discover";
const FRESH: i64 = DAY / 2;
/// Most cards in a row.
const MOST: usize = 30;
/// A publisher with fewer new comics than this gets no row of its own.
const LEAST: usize = 6;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Release {
    number: String,
    title: Option<String>,
    store_date: String,
    cover_url: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Item {
    run: FoundRun,
    issue: Release,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Row {
    key: String,
    title: String,
    items: Vec<Item>,
}

/// A release, and the number of the volume it is in.
type Dated = (u64, Release);

/// Collected editions are volumes of their own there, with a "#1" named
/// "TPB" or "Volume One".
fn is_book(title: &str) -> bool {
    title
        .to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| {
            matches!(
                w,
                "tpb"
                    | "hc"
                    | "sc"
                    | "gn"
                    | "ogn"
                    | "hardcover"
                    | "softcover"
                    | "omnibus"
                    | "volume"
                    | "vol"
            )
        })
}

fn release(v: &Value) -> Option<Dated> {
    let issue = comicvine::issue(v)?;
    if issue.title.as_deref().is_some_and(is_book) {
        return None;
    }
    Some((
        v["volume"]["id"].as_u64()?,
        Release {
            number: issue.number,
            title: issue.title,
            store_date: issue.store_date?,
            cover_url: issue.cover_url,
        },
    ))
}

fn major(run: &FoundRun) -> Option<usize> {
    let publisher = run.publisher.as_deref()?;
    MAJOR.iter().position(|m| same_publisher(m, publisher))
}

/// One card for each run, the publishers taking turns so that none fills the
/// row. Only the ones known for English originals: most of what comes out
/// there is a translation.
fn cards(releases: &[Dated], runs: &HashMap<u64, FoundRun>) -> Vec<Item> {
    let mut seen = HashSet::new();
    let mut by: BTreeMap<usize, Vec<Item>> = BTreeMap::new();
    for (volume, issue) in releases {
        if let Some(run) = runs.get(volume)
            && let Some(publisher) = major(run)
            && seen.insert(*volume)
        {
            by.entry(publisher).or_default().push(Item {
                run: run.clone(),
                issue: issue.clone(),
            });
        }
    }
    let mut lists: Vec<_> = by.into_values().map(Vec::into_iter).collect();
    let mut out = Vec::new();
    loop {
        let before = out.len();
        out.extend(lists.iter_mut().filter_map(Iterator::next));
        if out.len() == before {
            return out;
        }
    }
}

fn rows(
    today: NaiveDate,
    recent: &[Dated],
    first: &[Dated],
    coming: &[Dated],
    runs: &HashMap<u64, FoundRun>,
) -> Vec<Row> {
    let row = |key: String, title: String, mut items: Vec<Item>| {
        items.truncate(MOST);
        Row { key, title, items }
    };
    let fortnight = (today - Days::new(14)).to_string();
    let newest: Vec<Dated> = recent
        .iter()
        .filter(|r| r.1.store_date >= fortnight)
        .cloned()
        .collect();
    let mut out = vec![
        row(
            "released".into(),
            "Just released".into(),
            cards(&newest, runs),
        ),
        row(
            "first".into(),
            "New series to start".into(),
            cards(first, runs),
        ),
        row("coming".into(), "Coming soon".into(), cards(coming, runs)),
    ];
    let mut by: BTreeMap<usize, Vec<Item>> = BTreeMap::new();
    for item in cards(recent, runs) {
        if let Some(p) = major(&item.run) {
            by.entry(p).or_default().push(item);
        }
    }
    for (publisher, items) in by.into_iter().filter(|(_, i)| i.len() >= LEAST).take(5) {
        out.push(row(
            format!("publisher-{publisher}"),
            format!("New from {}", MAJOR[publisher]),
            items,
        ));
    }
    out.retain(|r| !r.items.is_empty());
    out
}

/// Where a run of the comic databases is in the library, if it is.
pub fn here(c: &Connection, source_id: &str) -> rusqlite::Result<Option<Value>> {
    c.query_row(
        "SELECT id, series_id FROM runs WHERE source_id = ?1",
        [source_id],
        |r| Ok(json!({ "run": r.get::<_, i64>(0)?, "series": r.get::<_, i64>(1)? })),
    )
    .optional()
}

impl Metadata {
    /// Issues by the day they come out.
    async fn releases(&self, filter: String, sort: &str, pages: usize) -> Result<Vec<Dated>> {
        let query = [
            ("filter", filter),
            ("sort", format!("store_date:{sort}")),
            (
                "field_list",
                "id,issue_number,name,store_date,image,volume".into(),
            ),
        ];
        Ok(self
            .list(
                Source::ComicVine,
                "issues",
                "/issues/",
                &query,
                pages,
                FRESH / 2,
                For::Background,
            )
            .await?
            .iter()
            .filter_map(release)
            .collect())
    }

    async fn make_discover(&self, today: NaiveDate) -> Result<Vec<Row>> {
        let days = |n| (today - Days::new(n)).to_string();
        let recent = self
            .releases(format!("store_date:{}|{today}", days(30)), "desc", 8)
            .await?;
        let first = self
            .releases(
                format!("issue_number:1,store_date:{}|{today}", days(90)),
                "desc",
                4,
            )
            .await?;
        let coming = self
            .releases(
                format!(
                    "store_date:{}|{}",
                    today + Days::new(1),
                    today + Days::new(45)
                ),
                "asc",
                4,
            )
            .await?;
        // Issues don't say who publishes them; their volumes do
        let mut seen = HashSet::new();
        let ids: Vec<String> = [&recent, &first, &coming]
            .into_iter()
            .flatten()
            .filter(|r| seen.insert(r.0))
            .map(|r| r.0.to_string())
            .collect();
        let mut runs = HashMap::new();
        for some in ids.chunks(comicvine::PAGE) {
            let query = [
                ("filter", format!("id:{}", some.join("|"))),
                ("field_list", super::RUN_FIELDS.to_string()),
            ];
            let found = self
                .list(
                    Source::ComicVine,
                    "volumes",
                    "/volumes/",
                    &query,
                    1,
                    FRESH / 2,
                    For::Background,
                )
                .await?;
            runs.extend(
                found
                    .iter()
                    .filter_map(|v| Some((v["id"].as_u64()?, comicvine::run(v)?))),
            );
        }
        Ok(rows(today, &recent, &first, &coming, &runs))
    }

    async fn discovered(&self) -> Result<Option<(i64, Vec<Row>)>> {
        let found: Option<(i64, String)> = self
            .db
            .read(|c| {
                c.query_row(
                    "SELECT fetched_at, body FROM metadata_cache WHERE key = ?1",
                    [KEY],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()
            })
            .await?;
        Ok(found.and_then(|(at, body)| Some((at, serde_json::from_str(&body).ok()?))))
    }

    pub async fn refresh_discover(&self) -> Result<()> {
        let rows = self
            .make_discover(chrono::Local::now().date_naive())
            .await?;
        let body = json!(rows).to_string();
        self.db
            .write(move |c| {
                c.execute(
                    "INSERT INTO metadata_cache (key, body, fetched_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (key) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
                    params![KEY, body, now()],
                )
                .map(|_| ())
            })
            .await
    }

    pub async fn run_discover(self) {
        let task = self.discover_task.clone();
        loop {
            let off = !self.sources().contains(&Source::ComicVine);
            task.set_off(off);
            let age = match self.discovered().await {
                Ok(Some((at, _))) => now() - at,
                _ => FRESH,
            };
            if off || age < FRESH {
                let wait = if off { 1800 } else { (FRESH - age).max(60) };
                // Woken by hand, it goes on even when nothing is due
                if !task.wait(Duration::from_secs(wait as u64)).await
                    || !self.sources().contains(&Source::ComicVine)
                {
                    continue;
                }
            }
            self.set_discover_error(None);
            let result = {
                let mut run = task.start();
                let result = self.refresh_discover().await;
                if let Err(e) = &result {
                    run.fail(e);
                }
                result
            };
            if let Err(e) = result {
                warn!("Discover could not be read: {e}");
                self.set_discover_error(Some(e.to_string()));
                task.wait(Duration::from_secs(1800)).await;
            }
        }
    }

    fn set_discover_error(&self, error: Option<String>) {
        if let Ok(mut e) = self.discover_error.lock() {
            *e = error;
        }
    }
}

/// The rows, each with what is in the library already.
#[get("/discover")]
async fn discover(req: HttpRequest, meta: web::Data<Metadata>) -> Result<HttpResponse> {
    users::current(&req)?;
    if !meta.sources().contains(&Source::ComicVine) {
        return Ok(HttpResponse::Ok().json(json!({ "state": "off", "rows": [] })));
    }
    let Some((_, rows)) = meta.discovered().await? else {
        let error = meta.discover_error.lock().ok().and_then(|e| e.clone());
        if let Some(e) = error {
            return Err(Error::ServiceUnavailable(e));
        }
        // The key may only just have been entered
        meta.discover_task.wake();
        return Ok(HttpResponse::Ok().json(json!({ "state": "making", "rows": [] })));
    };
    let rows: Vec<Value> = meta
        .db
        .read(move |c| {
            rows.iter()
                .map(|row| {
                    let items = row
                        .items
                        .iter()
                        .map(|i| {
                            Ok(json!({ "run": i.run, "issue": i.issue, "here": here(c, &i.run.source_id)? }))
                        })
                        .collect::<rusqlite::Result<Vec<_>>>()?;
                    Ok(json!({ "key": row.key, "title": row.title, "items": items }))
                })
                .collect()
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "state": "ready", "rows": rows })))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::Temp;
    use crate::library::tests::library;
    use wiremock::matchers::{path, query_param, query_param_contains};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn collected_editions_are_told_by_their_title() {
        for book in ["TPB", "Volume One", "Vol. 2", "Deluxe HC"] {
            assert!(is_book(book), "{book}");
        }
        for issue in ["The Moons of Gethsemane", "Revolver", "Voltage"] {
            assert!(!is_book(issue), "{issue}");
        }
    }

    #[actix_web::test]
    async fn rows_come_from_release_dates() {
        let t = Temp::new();
        let server = MockServer::start().await;
        let ok = |results: Value| {
            ResponseTemplate::new(200).set_body_json(json!({
                "status_code": 1, "number_of_total_results": results.as_array().unwrap().len(), "results": results
            }))
        };
        let issue = |id: u64, volume: u64, number: &str, date: &str, name: &str| json!({ "id": id, "issue_number": number, "name": name, "store_date": date, "volume": { "id": volume } });
        Mock::given(path("/issues/"))
            .and(query_param("filter", "store_date:2026-12-02|2027-01-01"))
            .respond_with(ok(json!([
                issue(1, 10, "5", "2026-12-30", "Night"),
                issue(2, 10, "4", "2026-12-23", "Dusk"),
                issue(3, 11, "9", "2026-12-23", ""),
                issue(4, 12, "3", "2026-12-23", "Nacht"),
                issue(5, 13, "1", "2026-12-20", "TPB"),
                issue(6, 14, "2", "2026-12-04", "")
            ])))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(path("/issues/"))
            .and(query_param_contains("filter", "issue_number:1,"))
            .respond_with(ok(json!([issue(7, 14, "1", "2026-11-04", "")])))
            .mount(&server)
            .await;
        Mock::given(path("/issues/"))
            .and(query_param("filter", "store_date:2027-01-02|2027-02-15"))
            .respond_with(ok(json!([])))
            .mount(&server)
            .await;
        Mock::given(path("/volumes/"))
            .and(query_param("filter", "id:10|11|12|14"))
            .respond_with(ok(json!([
                { "id": 10, "name": "Batman", "publisher": { "name": "DC Comics" } },
                { "id": 11, "name": "Saga", "publisher": { "name": "Image" } },
                { "id": 12, "name": "Batman", "publisher": { "name": "Panini Verlag" } },
                { "id": 14, "name": "Nova", "publisher": { "name": "Marvel" } }
            ])))
            .expect(1)
            .mount(&server)
            .await;
        let (lib, _) = library(&t).await;
        lib.config.write().unwrap().metadata.comicvine_key = "test".into();
        let uri = server.uri();
        let meta = Metadata::at(lib.config.clone(), lib.db.clone(), lib, &uri, &uri);
        let today = NaiveDate::from_ymd_opt(2027, 1, 1).unwrap();
        let rows = meta.make_discover(today).await.unwrap();
        let brief: Vec<String> = rows
            .iter()
            .map(|r| {
                let items: Vec<String> = r
                    .items
                    .iter()
                    .map(|i| format!("{} {}", i.run.name, i.issue.number))
                    .collect();
                format!("{}: {}", r.key, items.join(", "))
            })
            .collect();
        // Each run once, by its newest issue; no translation and no book
        assert_eq!(brief, ["released: Batman 5, Saga 9", "first: Nova 1"]);
    }
}
