//! Looking after the library: its folders, scans, and comics with problems.

use std::path::{Path, PathBuf};

use actix_web::{HttpRequest, HttpResponse, delete, get, post, web};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use super::Library;
use super::store::{self, now};
use crate::comics::filename::{Kind, Parsed, sort_value, tidy_number};
use crate::http_error::{Error, Result};
use crate::users::{self, Permission};

#[get("/libraries")]
async fn list_route(req: HttpRequest, lib: web::Data<Library>) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let all: Vec<Value> = lib
        .db
        .read(|c| {
            c.prepare(
                "SELECT l.id, l.name, l.path, l.scanned_at, COUNT(f.id),
                        SUM(f.state = 'ok'), SUM(f.state IN ('broken', 'unsupported')), SUM(f.state = 'missing'), SUM(f.size)
                 FROM libraries l LEFT JOIN files f ON f.library_id = l.id GROUP BY l.id ORDER BY l.name",
            )?
            .query_map([], |r| {
                let path: String = r.get(2)?;
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "name": r.get::<_, String>(1)?,
                    "reachable": Path::new(&path).is_dir(), "path": path,
                    "scanned_at": r.get::<_, Option<i64>>(3)?, "files": r.get::<_, i64>(4)?,
                    "ok": r.get::<_, Option<i64>>(5)?.unwrap_or(0), "problems": r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                    "missing": r.get::<_, Option<i64>>(7)?.unwrap_or(0), "size": r.get::<_, Option<i64>>(8)?.unwrap_or(0),
                }))
            })?
            .collect()
        })
        .await?;
    Ok(HttpResponse::Ok().json(all))
}

#[derive(Deserialize)]
struct NewLibrary {
    name: String,
    path: String,
}

/// Add a folder. It must exist, and not overlap one that is there already.
#[post("/libraries")]
async fn add_route(
    req: HttpRequest,
    lib: web::Data<Library>,
    body: web::Json<NewLibrary>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let b = body.into_inner();
    let path = PathBuf::from(b.path.trim());
    if !path.is_absolute() || !path.is_dir() {
        return Err(Error::BadRequest(
            "That folder doesn't exist on the server".into(),
        ));
    }
    let taken: Vec<String> = lib
        .db
        .read(|c| {
            c.prepare("SELECT path FROM libraries")?
                .query_map([], |r| r.get(0))?
                .collect()
        })
        .await?;
    for other in taken {
        let other = PathBuf::from(other);
        if path.starts_with(&other) || other.starts_with(&path) {
            return Err(Error::BadRequest(format!(
                "It overlaps with {}",
                other.display()
            )));
        }
    }
    let name = match b.name.trim() {
        "" => path
            .file_name()
            .map_or("Comics".into(), |n| n.to_string_lossy().into_owned()),
        n => n.to_string(),
    };
    let text = path.to_string_lossy().into_owned();
    let id: i64 = lib
        .db
        .write(move |c| {
            c.query_row(
                "INSERT INTO libraries (name, path, created_at) VALUES (?1, ?2, ?3) RETURNING id",
                params![name, text, now()],
                |r| r.get(0),
            )
        })
        .await?;
    start_scan(&lib, Some(id));
    Ok(HttpResponse::Ok().json(json!({ "id": id })))
}

/// Forget a folder. The comics in it stay where they are.
#[delete("/libraries/{id}")]
async fn remove_route(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let id = id.into_inner();
    let _turn = lib.scanning.lock().await;
    lib.db
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute("DELETE FROM libraries WHERE id = ?1", [id])?;
            store::prune(&tx)?;
            tx.commit()
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

fn start_scan(lib: &Library, id: Option<i64>) {
    let lib = lib.clone();
    actix_web::rt::spawn(async move {
        // Its result is in the scan's progress
        let _ = match id {
            Some(id) => lib.scan(id).await,
            None => lib.scan_all().await,
        };
    });
}

#[derive(Deserialize)]
struct ScanQuery {
    library: Option<i64>,
}

#[post("/scan")]
async fn scan_route(
    req: HttpRequest,
    lib: web::Data<Library>,
    q: web::Query<ScanQuery>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    if lib.scan_progress().running {
        return Err(Error::Conflict("A scan is running already".into()));
    }
    start_scan(&lib, q.library);
    Ok(HttpResponse::Accepted().json(json!({ "success": true })))
}

#[get("/scan")]
async fn scan_status(req: HttpRequest, lib: web::Data<Library>) -> Result<HttpResponse> {
    users::current(&req)?;
    Ok(HttpResponse::Ok().json(lib.scan_progress()))
}

#[derive(Deserialize)]
struct BrowseQuery {
    path: Option<String>,
}

/// Folders on the server, for picking a library folder.
#[get("/folders")]
async fn folders_route(req: HttpRequest, q: web::Query<BrowseQuery>) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let path = q.into_inner().path.filter(|p| !p.trim().is_empty());
    let out = tokio::task::spawn_blocking(move || -> std::io::Result<Value> {
        let Some(path) = path else {
            let roots: Vec<String> = if cfg!(windows) {
                ('A'..='Z')
                    .map(|d| format!("{d}:\\"))
                    .filter(|d| Path::new(d).exists())
                    .collect()
            } else {
                vec!["/".into()]
            };
            return Ok(json!({ "path": null, "parent": null, "folders": roots }));
        };
        let path = PathBuf::from(path);
        let mut folders: Vec<String> = std::fs::read_dir(&path)?
            .flatten()
            .filter(|e| e.path().is_dir())
            .filter(|e| !e.file_name().to_string_lossy().starts_with(['.', '$']))
            .map(|e| e.path().to_string_lossy().into_owned())
            .collect();
        folders.sort_by(|a, b| crate::comics::archive::natural(a, b));
        Ok(json!({
            "path": path.to_string_lossy(),
            "parent": path.parent().map(|p| p.to_string_lossy().into_owned()).unwrap_or_default(),
            "folders": folders,
        }))
    })
    .await
    .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
    .map_err(|e| Error::BadRequest(format!("That folder can't be opened: {e}")))?;
    Ok(HttpResponse::Ok().json(out))
}

/// Comics that can't be read, have gone, or no one knows what they are.
#[get("/problems")]
async fn problems_route(req: HttpRequest, lib: web::Data<Library>) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let all: Vec<Value> = lib
        .db
        .read(|c| {
            c.prepare(
                "SELECT id, path, state, error, issue_id, size FROM files WHERE state <> 'ok' ORDER BY state, path LIMIT 500",
            )?
            .query_map([], |r| {
                Ok(json!({
                    "id": r.get::<_, i64>(0)?, "path": r.get::<_, String>(1)?, "state": r.get::<_, String>(2)?,
                    "error": r.get::<_, Option<String>>(3)?, "issue_id": r.get::<_, Option<i64>>(4)?, "size": r.get::<_, i64>(5)?,
                }))
            })?
            .collect()
        })
        .await?;
    Ok(HttpResponse::Ok().json(all))
}

/// Forget comics that are gone for good.
#[post("/problems/forget-missing")]
async fn forget_missing(req: HttpRequest, lib: web::Data<Library>) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let _turn = lib.scanning.lock().await;
    let n = lib
        .db
        .write(|c| {
            let tx = c.transaction()?;
            let n = tx.execute("DELETE FROM files WHERE state = 'missing'", [])?;
            store::prune(&tx)?;
            tx.commit()?;
            Ok(n)
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "forgotten": n })))
}

#[derive(Deserialize)]
struct Refile {
    series: String,
    number: String,
    #[serde(default)]
    kind: Kind,
    year: Option<i32>,
    title: Option<String>,
}

/// Say what a comic really is. Later scans keep it that way.
#[post("/issues/{id}/refile")]
async fn refile(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    body: web::Json<Refile>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (id, b) = (id.into_inner(), body.into_inner());
    if b.series.trim().is_empty() {
        return Err(Error::BadRequest("Enter the series".into()));
    }
    let parsed = Parsed {
        series: b.series.trim().into(),
        number: Some(tidy_number(&b.number)).filter(|n| n != "0" || b.number.contains('0')),
        kind: b.kind,
        run_year: b.year,
        title: b.title.filter(|t| !t.trim().is_empty()),
        ..Default::default()
    };
    let to: Option<i64> = lib
        .db
        .write(move |c| {
            let tx = c.transaction()?;
            let there: bool = tx.query_row(
                "SELECT EXISTS (SELECT 1 FROM issues WHERE id = ?1)",
                [id],
                |r| r.get(0),
            )?;
            if !there {
                return Ok(None);
            }
            let to = store::place(&tx, &parsed, None)?;
            tx.execute("UPDATE files SET locked = 1 WHERE issue_id = ?1", [id])?;
            let known: bool = tx.query_row(
                "SELECT source_id IS NOT NULL FROM issues WHERE id = ?1",
                [id],
                |r| r.get(0),
            )?;
            if known {
                // The real issue stays, without the file that wasn't it
                tx.execute(
                    "UPDATE files SET issue_id = ?2 WHERE issue_id = ?1",
                    [id, to],
                )?;
            } else {
                store::merge_issue(&tx, id, to)?;
            }
            store::prune(&tx)?;
            tx.commit()?;
            Ok(Some(to))
        })
        .await?;
    let to = to.ok_or_else(|| Error::NotFound("No such issue".into()))?;
    lib.scanned.send_modify(|n| *n += 1);
    Ok(HttpResponse::Ok().json(json!({ "issue": to })))
}

/// Write a column by hand, which a refresh then leaves alone.
fn write_by_hand(
    c: &rusqlite::Connection,
    table: &str,
    id: i64,
    column: &str,
    value: &dyn rusqlite::ToSql,
) -> rusqlite::Result<()> {
    c.execute(
        &format!(
            "UPDATE {table} SET {column} = ?2, edited = CASE WHEN instr(edited, ',{column},') THEN edited
                WHEN edited = '' THEN ',{column},' ELSE edited || '{column},' END WHERE id = ?1"
        ),
        params![id, value],
    )
    .map(|_| ())
}

/// "2016", "2016-06" or "2016-06-15"
fn is_date(text: &str) -> bool {
    match text.len() {
        4 => text.bytes().all(|b| b.is_ascii_digit()),
        7 => chrono::NaiveDate::parse_from_str(&format!("{text}-01"), "%Y-%m-%d").is_ok(),
        10 => chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok(),
        _ => false,
    }
}

/// What someone wrote about an issue. Only what is in it changes; empty
/// clears it.
#[derive(Deserialize)]
struct IssueDetails {
    title: Option<String>,
    cover_date: Option<String>,
    store_date: Option<String>,
    description: Option<String>,
    /// Let the comic databases fill everything in again.
    #[serde(default)]
    reset: bool,
}

#[post("/issues/{id}/details")]
async fn edit_issue(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    body: web::Json<IssueDetails>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    lib.edit_issue(id.into_inner(), body.into_inner()).await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

impl Library {
    async fn edit_issue(&self, id: i64, b: IssueDetails) -> Result<()> {
        let fields: Vec<(&'static str, Option<String>)> = [
            ("title", b.title),
            ("cover_date", b.cover_date),
            ("store_date", b.store_date),
            ("description", b.description),
        ]
        .into_iter()
        .filter_map(|(k, v)| Some((k, Some(v?.trim().to_string()).filter(|v| !v.is_empty()))))
        .collect();
        for (key, value) in &fields {
            if key.ends_with("date") && value.as_deref().is_some_and(|d| !is_date(d)) {
                return Err(Error::BadRequest(
                    "Write dates as year, month and day, such as 2016-06-15".into(),
                ));
            }
        }
        let there = self
            .db
            .write(move |c| {
                let tx = c.transaction()?;
                let there: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM issues WHERE id = ?1)",
                    [id],
                    |r| r.get(0),
                )?;
                if b.reset {
                    // Only what there is another source for goes
                    tx.execute(
                        "UPDATE issues SET title = CASE WHEN instr(edited, ',title,') THEN NULL ELSE title END,
                            description = CASE WHEN instr(edited, ',description,') THEN NULL ELSE description END
                         WHERE id = ?1 AND source_id IS NOT NULL",
                        [id],
                    )?;
                    tx.execute("UPDATE issues SET edited = '' WHERE id = ?1", [id])?;
                }
                for (key, value) in &fields {
                    write_by_hand(&tx, "issues", id, key, value)?;
                }
                tx.commit()?;
                Ok(there)
            })
            .await?;
        if there {
            Ok(())
        } else {
            Err(Error::NotFound("No such issue".into()))
        }
    }
}

#[derive(Deserialize)]
struct RunUpdate {
    /// The year it started.
    year: i32,
}

#[post("/runs/{id}/update")]
async fn update_run(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    body: web::Json<RunUpdate>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (id, year) = (id.into_inner(), body.year);
    if !(1800..=2200).contains(&year) {
        return Err(Error::BadRequest("Enter the year it started".into()));
    }
    lib.db
        .write(move |c| write_by_hand(c, "runs", id, "year", &year))
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct SeriesUpdate {
    name: Option<String>,
    right_to_left: Option<bool>,
    publisher: Option<String>,
    description: Option<String>,
}

#[post("/series/{id}/update")]
async fn update_series(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    body: web::Json<SeriesUpdate>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (id, b) = (id.into_inner(), body.into_inner());
    lib.db
        .write(move |c| {
            let tx = c.transaction()?;
            if let Some(rtl) = b.right_to_left {
                tx.execute("UPDATE series SET right_to_left = ?2 WHERE id = ?1", params![id, rtl])?;
            }
            let text = |t: String| Some(t.trim().to_string()).filter(|t| !t.is_empty());
            if let Some(description) = b.description {
                write_by_hand(&tx, "series", id, "description", &text(description))?;
            }
            if let Some(publisher) = b.publisher.map(text) {
                write_by_hand(&tx, "series", id, "publisher", &publisher)?;
                // Files are put in the folder of the run's
                let runs: Vec<i64> = tx
                    .prepare("SELECT id FROM runs WHERE series_id = ?1")?
                    .query_map([id], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                for run in runs {
                    write_by_hand(&tx, "runs", run, "publisher", &publisher)?;
                }
            }
            if let Some(name) = b.name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()) {
                // Files still carry the old name, which keeps leading here
                tx.execute(
                    "INSERT INTO series_aliases (key, series_id) SELECT key, id FROM series WHERE id = ?1 AND key <> ?2
                     ON CONFLICT (key) DO UPDATE SET series_id = excluded.series_id",
                    params![id, crate::comics::filename::key(&name)],
                )?;
                tx.execute(
                    "UPDATE series SET key = ?2 WHERE id = ?1",
                    params![id, crate::comics::filename::key(&name)],
                )?;
                write_by_hand(&tx, "series", id, "name", &name)?;
            }
            tx.commit()
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct Merge {
    into: i64,
}

/// Put every run of one series under another.
#[post("/series/{id}/merge")]
async fn merge_route(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
    body: web::Json<Merge>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (from, into) = (id.into_inner(), body.into);
    if from == into {
        return Err(Error::BadRequest(
            "Pick another series to merge it into".into(),
        ));
    }
    let done = lib
        .db
        .write(move |c| {
            let tx = c.transaction()?;
            let there: bool = tx.query_row(
                "SELECT COUNT(*) = 2 FROM series WHERE id IN (?1, ?2)",
                [from, into],
                |r| r.get(0),
            )?;
            if !there {
                return Ok(false);
            }
            merge_series(&tx, from, into)?;
            tx.commit()?;
            Ok(true)
        })
        .await?;
    if !done {
        return Err(Error::NotFound("No such series".into()));
    }
    Ok(HttpResponse::Ok().json(json!({ "series": into })))
}

pub fn merge_series(c: &rusqlite::Connection, from: i64, into: i64) -> rusqlite::Result<()> {
    // Runs that are the same one, by their year, become one
    let pairs: Vec<(i64, i64)> = c
        .prepare(
            "SELECT a.id, MIN(b.id) FROM runs a JOIN runs b ON b.series_id = ?2 AND b.books = a.books AND b.year IS a.year
             WHERE a.series_id = ?1 AND (a.source_id IS NULL OR b.source_id IS NULL) GROUP BY a.id",
        )?
        .query_map([from, into], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (a, b) in pairs {
        merge_run(c, a, b)?;
    }
    c.execute(
        "UPDATE runs SET series_id = ?2 WHERE series_id = ?1",
        [from, into],
    )?;
    c.execute(
        "UPDATE series_aliases SET series_id = ?2 WHERE series_id = ?1",
        [from, into],
    )?;
    c.execute(
        "INSERT INTO series_aliases (key, series_id) SELECT a.key, ?2 FROM series a JOIN series b ON b.id = ?2
         WHERE a.id = ?1 AND a.key <> b.key ON CONFLICT (key) DO UPDATE SET series_id = excluded.series_id",
        [from, into],
    )?;
    c.execute("DELETE FROM series WHERE id = ?1", [from])?;
    Ok(())
}

/// Move the issues of run `from` into `to`; `from` goes.
pub fn merge_run(c: &rusqlite::Connection, from: i64, to: i64) -> rusqlite::Result<()> {
    if from == to {
        return Ok(());
    }
    let issues: Vec<(i64, Option<i64>)> = c
        .prepare(
            "SELECT a.id, b.id FROM issues a LEFT JOIN issues b ON b.run_id = ?2 AND b.kind = a.kind AND b.number = a.number
             WHERE a.run_id = ?1",
        )?
        .query_map([from, to], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    for (a, b) in issues {
        match b {
            Some(b) => store::merge_issue(c, a, b)?,
            None => {
                c.execute("UPDATE issues SET run_id = ?2 WHERE id = ?1", [a, to])?;
            }
        }
    }
    // The run that stays takes over what only the other one knew
    c.execute(
        "INSERT INTO follows (run_id, backlog, user_id, added_at) SELECT ?2, backlog, user_id, added_at FROM follows WHERE run_id = ?1
         ON CONFLICT DO NOTHING",
        [from, to],
    )?;
    let theirs: Option<(Option<String>, Option<i32>)> = c
        .query_row(
            "SELECT source_id, year FROM runs WHERE id = ?1",
            [from],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    c.execute("DELETE FROM runs WHERE id = ?1", [from])?;
    if let Some((source, year)) = theirs {
        c.execute(
            "UPDATE runs SET source_id = COALESCE(source_id, ?2), year = COALESCE(year, ?3) WHERE id = ?1",
            params![to, source, year],
        )?;
    }
    Ok(())
}

/// Split a run off into a series of its own.
#[post("/runs/{id}/split")]
async fn split_route(
    req: HttpRequest,
    lib: web::Data<Library>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let id = id.into_inner();
    let made: Option<i64> = lib
        .db
        .write(move |c| {
            let tx = c.transaction()?;
            let run: Option<(String, Option<i32>, Option<String>)> = tx
                .query_row(
                    "SELECT s.name, r.year, COALESCE(r.publisher, s.publisher) FROM runs r JOIN series s ON s.id = r.series_id
                     WHERE r.id = ?1 AND (SELECT COUNT(*) FROM runs WHERE series_id = r.series_id) > 1",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
                )
                .optional()?;
            let Some((name, year, publisher)) = run else {
                return Ok(None);
            };
            let name = match year {
                Some(y) => format!("{name} ({y})"),
                None => format!("{name} (2)"),
            };
            let series: i64 = tx.query_row(
                "INSERT INTO series (name, key, publisher, created_at) VALUES (?1, ?2, ?3, ?4) RETURNING id",
                params![name, crate::comics::filename::key(&name), publisher, now()],
                |r| r.get(0),
            )?;
            tx.execute("UPDATE runs SET series_id = ?2 WHERE id = ?1", [id, series])?;
            // Scans would otherwise file these under the old series again
            tx.execute("UPDATE files SET locked = 1 WHERE issue_id IN (SELECT id FROM issues WHERE run_id = ?1)", [id])?;
            tx.commit()?;
            Ok(Some(series))
        })
        .await?;
    let series = made.ok_or_else(|| Error::BadRequest("It is the series' only run".into()))?;
    Ok(HttpResponse::Ok().json(json!({ "series": series })))
}

/// Add or find an issue row of a run, as the comic databases list it.
pub fn upsert_issue(
    c: &rusqlite::Connection,
    run: i64,
    kind: Kind,
    number: &str,
) -> rusqlite::Result<i64> {
    let number = tidy_number(number);
    c.query_row(
        "INSERT INTO issues (run_id, kind, number, sort, created_at) VALUES (?1, ?2, ?3, ?4, ?5)
         ON CONFLICT (run_id, kind, number) DO UPDATE SET sort = excluded.sort RETURNING id",
        params![run, kind.as_str(), number, sort_value(&number), now()],
        |r| r.get(0),
    )
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(list_route)
        .service(add_route)
        .service(remove_route)
        .service(scan_route)
        .service(scan_status)
        .service(folders_route)
        .service(problems_route)
        .service(forget_missing)
        .service(refile)
        .service(update_series)
        .service(update_run)
        .service(edit_issue)
        .service(merge_route)
        .service(split_route);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::{Temp, write_cbz};
    use crate::library::tests::library;

    #[actix_web::test]
    async fn details_are_written_and_given_back() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        write_cbz(&t.0.join("comics/Saga 001 (2012).cbz"), 2, None);
        lib.scan(id).await.unwrap();
        let edit = |title: Option<&str>, store: Option<&str>, reset| IssueDetails {
            title: title.map(Into::into),
            cover_date: None,
            store_date: store.map(Into::into),
            description: None,
            reset,
        };
        let row = || async {
            lib.db
                .read(|c| {
                    c.query_row("SELECT title, store_date, edited FROM issues", [], |r| {
                        Ok((
                            r.get::<_, Option<String>>(0)?,
                            r.get::<_, Option<String>>(1)?,
                            r.get::<_, String>(2)?,
                        ))
                    })
                })
                .await
                .unwrap()
        };
        let text = |s: &str| Some(s.to_string());
        lib.edit_issue(1, edit(Some(" First "), Some("2012-03-14"), false))
            .await
            .unwrap();
        lib.edit_issue(1, edit(Some("One"), None, false))
            .await
            .unwrap();
        assert_eq!(
            row().await,
            (text("One"), text("2012-03-14"), ",title,store_date,".into())
        );
        for bad in ["14-03-2012", "2012-13", "soon"] {
            assert!(
                lib.edit_issue(1, edit(None, Some(bad), false))
                    .await
                    .is_err()
            );
        }
        assert!(
            lib.edit_issue(9, edit(Some("x"), None, false))
                .await
                .is_err()
        );
        lib.edit_issue(1, edit(None, None, true)).await.unwrap();
        assert_eq!(row().await.2, "");
    }
}
