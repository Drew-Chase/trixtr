//! Following, missing issues, releases that need a yes, and downloads that
//! need a look.

use actix_web::{HttpRequest, HttpResponse, delete, get, post, web};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{Acquire, Found, update_wanted};
use crate::comics::filename::{Kind, Parsed, parse_name, tidy_number};
use crate::http_error::{Error, Result};
use crate::indexers::Purpose;
use crate::library::catalog;
use crate::library::store::now;
use crate::users::{self, Permission};

#[derive(Deserialize)]
struct Follow {
    /// Also get what is out already.
    #[serde(default)]
    backlog: bool,
}

#[post("/runs/{id}/follow")]
async fn follow(
    req: HttpRequest,
    a: web::Data<Acquire>,
    id: web::Path<i64>,
    body: web::Json<Follow>,
) -> Result<HttpResponse> {
    let user = users::require(&req, Permission::DownloadsManage).await?.id;
    let (id, backlog) = (id.into_inner(), body.backlog);
    let known = a
        .db
        .write(move |c| {
            let tx = c.transaction()?;
            let known: Option<bool> = tx
                .query_row("SELECT source_id IS NOT NULL FROM runs WHERE id = ?1", [id], |r| r.get(0))
                .optional()?;
            if known == Some(true) {
                tx.execute(
                    "INSERT INTO follows (run_id, backlog, user_id, added_at) VALUES (?1, ?2, ?3, ?4)
                     ON CONFLICT (run_id) DO UPDATE SET backlog = excluded.backlog",
                    params![id, backlog, user, now()],
                )?;
                if !backlog {
                    // Followed for everything before, and now just for new ones
                    tx.execute("DELETE FROM wanted WHERE state = 'wanted' AND issue_id IN (SELECT id FROM issues WHERE run_id = ?1)", [id])?;
                }
                update_wanted(&tx)?;
                tx.commit()?;
            }
            Ok(known)
        })
        .await?;
    if known == Some(true) {
        a.start_looking();
    }
    match known {
        Some(true) => Ok(HttpResponse::Ok().json(json!({ "success": true }))),
        Some(false) => Err(Error::BadRequest(
            "Match this run first: without its issue list there is no telling what is missing"
                .into(),
        )),
        None => Err(Error::NotFound("No such run".into())),
    }
}

#[delete("/runs/{id}/follow")]
async fn unfollow(
    req: HttpRequest,
    a: web::Data<Acquire>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    let id = id.into_inner();
    a.db.write(move |c| {
        let tx = c.transaction()?;
        tx.execute("DELETE FROM follows WHERE run_id = ?1", [id])?;
        tx.execute("DELETE FROM wanted WHERE state <> 'downloading' AND issue_id IN (SELECT id FROM issues WHERE run_id = ?1)", [id])?;
        tx.commit()
    })
    .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

/// Missing issues being looked for, and how that goes.
#[get("/wanted")]
async fn wanted(req: HttpRequest, a: web::Data<Acquire>) -> Result<HttpResponse> {
    let user = users::require(&req, Permission::ActivityView).await?.id;
    let out: Vec<Value> = a
        .db
        .read(move |c| {
            let cards = catalog::cards(
                c,
                user,
                "WHERE w.issue_id IS NOT NULL ORDER BY w.state = 'ignored', s.key, r.year, i.sort LIMIT 1000",
                &[],
            )?;
            let mut more = c.prepare(
                "SELECT searches, searched_at, note, (SELECT COUNT(*) FROM candidates WHERE issue_id = ?1 AND state = 'waiting')
                 FROM wanted WHERE issue_id = ?1",
            )?;
            cards
                .into_iter()
                .map(|card| {
                    more.query_row([card.id], |r| {
                        Ok(json!({ "issue": card, "searches": r.get::<_, i64>(0)?, "searched_at": r.get::<_, Option<i64>>(1)?,
                                   "note": r.get::<_, Option<String>>(2)?, "waiting": r.get::<_, i64>(3)? }))
                    })
                })
                .collect()
        })
        .await?;
    Ok(HttpResponse::Ok().json(out))
}

fn can_search(a: &Acquire) -> Result<()> {
    if a.indexers.list().iter().all(|i| !i.enabled) {
        return Err(Error::BadRequest(
            "Add an indexer in the settings first".into(),
        ));
    }
    Ok(())
}

/// Look for an issue now, and take what is surely it.
#[post("/issues/{id}/get")]
async fn get_issue(
    req: HttpRequest,
    a: web::Data<Acquire>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    can_search(&a)?;
    let found: Found = a.get(id.into_inner()).await?;
    Ok(HttpResponse::Ok().json(found))
}

/// Stop looking for an issue.
#[post("/issues/{id}/ignore")]
async fn ignore(
    req: HttpRequest,
    a: web::Data<Acquire>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    let id = id.into_inner();
    a.db.write(move |c| {
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE wanted SET state = 'ignored' WHERE issue_id = ?1 AND state = 'wanted'",
            [id],
        )?;
        tx.execute(
            "DELETE FROM candidates WHERE issue_id = ?1 AND state = 'waiting'",
            [id],
        )?;
        tx.commit()
    })
    .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

/// Everything the indexers have for an issue, judged, for picking by hand.
#[get("/issues/{id}/releases")]
async fn releases(
    req: HttpRequest,
    a: web::Data<Acquire>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::IndexersSearch).await?;
    can_search(&a)?;
    let target = a
        .target(id.into_inner())
        .await?
        .ok_or_else(|| Error::NotFound("No such issue".into()))?;
    let found = a.look(&target, Purpose::Interactive).await?;
    let out: Vec<Value> = found
        .into_iter()
        .map(|(release, judged)| json!({ "release": release, "judged": judged }))
        .collect();
    Ok(HttpResponse::Ok().json(out))
}

#[derive(Deserialize)]
struct Grab {
    /// The id of a search result.
    id: String,
    issue: Option<i64>,
}

#[post("/grab")]
async fn grab(
    req: HttpRequest,
    a: web::Data<Acquire>,
    body: web::Json<Grab>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    let found = a.indexers.cached(&body.id)?;
    let job = a
        .grab(
            body.issue,
            &found.indexer_id,
            &found.release.title,
            &found.release.link,
        )
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "job": job })))
}

/// How getting the missing issues of a run goes.
#[get("/runs/{id}/getting")]
async fn getting(
    req: HttpRequest,
    a: web::Data<Acquire>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::current(&req)?;
    Ok(HttpResponse::Ok().json(a.getting(id.into_inner()).await?))
}

/// How far each comic on its way is, for the bars below them.
#[get("/downloading")]
async fn downloading(req: HttpRequest, a: web::Data<Acquire>) -> Result<HttpResponse> {
    users::current(&req)?;
    Ok(HttpResponse::Ok().json(a.downloading().await?))
}

/// Releases that need a yes, and downloads that need a look.
#[get("/review")]
async fn review(req: HttpRequest, a: web::Data<Acquire>) -> Result<HttpResponse> {
    let user = users::require(&req, Permission::ActivityView).await?.id;
    let (candidates, imports) = a
        .db
        .read(move |c| {
            type Row = (i64, i64, Value);
            let rows: Vec<Row> = c
                .prepare(
                    "SELECT id, issue_id, title, indexer, size, posted, score, reasons FROM candidates WHERE state = 'waiting'
                     ORDER BY created_at DESC, issue_id, score DESC LIMIT 200",
                )?
                .query_map([], |r| {
                    Ok((r.get(0)?, r.get(1)?, json!({
                        "id": r.get::<_, i64>(0)?, "title": r.get::<_, String>(2)?, "indexer": r.get::<_, String>(3)?,
                        "size": r.get::<_, i64>(4)?, "posted": r.get::<_, Option<i64>>(5)?, "score": r.get::<_, i64>(6)?,
                        "reasons": r.get::<_, String>(7)?,
                    })))
                })?
                .collect::<rusqlite::Result<_>>()?;
            let mut candidates: Vec<Value> = Vec::new();
            let mut last = None;
            for (_, issue, release) in rows {
                if last != Some(issue) {
                    let Some(card) = catalog::cards(c, user, "WHERE i.id = ?2", &[&issue])?.pop() else {
                        continue;
                    };
                    candidates.push(json!({ "issue": card, "releases": [] }));
                    last = Some(issue);
                }
                if let Some(list) = candidates.last_mut().and_then(|v| v["releases"].as_array_mut()) {
                    list.push(release);
                }
            }
            let imports: Vec<Value> = c
                .prepare("SELECT job_id, issue_id, title, note, storage, updated_at FROM imports WHERE state = 'review' ORDER BY updated_at DESC LIMIT 200")?
                .query_map([], |r| {
                    let title: String = r.get(2)?;
                    Ok(json!({ "job": r.get::<_, String>(0)?, "issue_id": r.get::<_, Option<i64>>(1)?, "guess": parse_name(&title),
                               "title": title, "note": r.get::<_, Option<String>>(3)?, "storage": r.get::<_, Option<String>>(4)?,
                               "at": r.get::<_, i64>(5)? }))
                })?
                .collect::<rusqlite::Result<_>>()?;
            Ok((candidates, imports))
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "candidates": candidates, "imports": imports })))
}

#[post("/candidates/{id}/{answer}")]
async fn answer(
    req: HttpRequest,
    a: web::Data<Acquire>,
    path: web::Path<(i64, String)>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    let (id, answer) = path.into_inner();
    match answer.as_str() {
        "take" => {
            let (target, indexer, title, link) = a
                .waiting_target(id)
                .await?
                .ok_or_else(|| Error::NotFound("That release isn't waiting any more".into()))?;
            let issue = target.issue;
            a.grab(Some(issue), &indexer, &title, &link).await?;
            a.db.write(move |c| {
                c.execute(
                    "DELETE FROM candidates WHERE issue_id = ?1 AND state = 'waiting'",
                    [issue],
                )
                .map(|_| ())
            })
            .await?;
        }
        "reject" => {
            a.db.write(move |c| {
                c.execute(
                    "UPDATE candidates SET state = 'rejected' WHERE id = ?1",
                    [id],
                )
                .map(|_| ())
            })
            .await?;
        }
        _ => return Err(Error::BadRequest("Take or reject it".into())),
    }
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[derive(Deserialize)]
struct FileAs {
    series: String,
    #[serde(default)]
    number: String,
    #[serde(default)]
    kind: Kind,
    /// The year its run started.
    run_year: Option<i32>,
    year: Option<i32>,
    title: Option<String>,
}

#[post("/imports/{job}/file")]
async fn file(
    req: HttpRequest,
    a: web::Data<Acquire>,
    job: web::Path<String>,
    body: web::Json<FileAs>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    let b = body.into_inner();
    if b.series.trim().is_empty() || (b.number.trim().is_empty() && b.kind != Kind::Collected) {
        return Err(Error::BadRequest(
            "Enter the series and the issue's number".into(),
        ));
    }
    let what = Parsed {
        series: b.series.trim().into(),
        number: Some(b.number.trim())
            .filter(|n| !n.is_empty())
            .map(tidy_number),
        kind: b.kind,
        run_year: b.run_year,
        year: b.year,
        title: b.title.filter(|t| !t.trim().is_empty()),
        ..Default::default()
    };
    a.file_by_hand(job.into_inner(), what).await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[post("/imports/{job}/retry")]
async fn retry(
    req: HttpRequest,
    a: web::Data<Acquire>,
    job: web::Path<String>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    a.retry_import(job.into_inner()).await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

/// Leave a download where it is, and stop asking about it.
#[post("/imports/{job}/dismiss")]
async fn dismiss(
    req: HttpRequest,
    a: web::Data<Acquire>,
    job: web::Path<String>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::DownloadsManage).await?;
    let job = job.into_inner();
    a.db.write(move |c| {
        let tx = c.transaction()?;
        tx.execute(
            "UPDATE wanted SET state = 'ignored' WHERE state = 'downloading' AND issue_id = (SELECT issue_id FROM imports WHERE job_id = ?1)",
            [&job],
        )?;
        tx.execute("UPDATE imports SET state = 'done', note = 'left in the download folder', updated_at = ?2 WHERE job_id = ?1 AND state = 'review'", params![job, now()])?;
        tx.commit()
    })
    .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(follow)
        .service(unfollow)
        .service(wanted)
        .service(get_issue)
        .service(ignore)
        .service(releases)
        .service(grab)
        .service(getting)
        .service(downloading)
        .service(review)
        .service(answer)
        .service(file)
        .service(retry)
        .service(dismiss);
}
