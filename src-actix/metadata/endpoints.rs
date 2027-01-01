//! Searching the comic databases, Fix Match, and adding a series without
//! having any of it yet.

use actix_web::{HttpRequest, HttpResponse, get, post, web};
use rusqlite::{OptionalExtension, params};
use serde::Deserialize;
use serde_json::{Value, json};

use super::lane::For;
use super::{DAY, Metadata, Source, discover};
use crate::comics::filename::key;
use crate::http_error::{Error, Result};
use crate::library::catalog;
use crate::library::store;
use crate::users::{self, Permission};

#[derive(Deserialize)]
struct SearchQuery {
    q: String,
    /// "metron" to ask that one, whatever Comic Vine has.
    source: Option<String>,
}

/// Runs of that name, best fits first.
#[get("/metadata/search")]
async fn search(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    query: web::Query<SearchQuery>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let SearchQuery { q, source } = query.into_inner();
    let all = meta.sources();
    let mut sources = all.clone();
    if sources.is_empty() {
        return Err(Error::BadRequest(
            "Add a Comic Vine key or a Metron account in the settings first".into(),
        ));
    }
    if source.as_deref() == Some("metron") {
        sources.retain(|s| *s == Source::Metron);
    }
    let (mut found, mut failed, mut asked) = (Vec::new(), None, None);
    for source in sources {
        asked = Some(source);
        match meta.search_runs(source, &q, For::Person).await {
            Ok(f) => found.extend(f),
            Err(e) => failed = Some(e),
        }
        // The second one is for what the first lacks
        if !found.is_empty() {
            break;
        }
    }
    if let (true, Some(e)) = (found.is_empty(), failed) {
        return Err(e);
    }
    let wanted = key(&q);
    found.sort_by_key(|f| {
        let k = key(&f.name);
        (
            k != wanted,
            !k.starts_with(&wanted),
            std::cmp::Reverse(f.issue_count),
        )
    });
    found.truncate(60);
    let out: Vec<Value> = meta
        .db
        .read(move |c| {
            found
                .iter()
                .map(|f| Ok(json!({ "run": f, "here": discover::here(c, &f.source_id)? })))
                .collect()
        })
        .await?;
    let other = asked == Some(Source::ComicVine) && all.contains(&Source::Metron);
    Ok(HttpResponse::Ok().json(json!({ "runs": out, "metron": other })))
}

#[derive(Deserialize)]
struct ImageQuery {
    url: String,
    w: Option<u32>,
}

/// A cover from a comic database, for search results. Only from their own
/// servers: this must not become a way to reach others.
#[get("/metadata/image")]
async fn image(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    q: web::Query<ImageQuery>,
) -> Result<HttpResponse> {
    users::current(&req)?;
    let url =
        reqwest::Url::parse(&q.url).map_err(|_| Error::BadRequest("Not an address".into()))?;
    let known = matches!(
        url.host_str(),
        Some("comicvine.gamespot.com" | "static.metron.cloud" | "metron.cloud")
    );
    if url.scheme() != "https" || !known || url.port().is_some() {
        return Err(Error::Forbidden(
            "Only covers of the comic databases".into(),
        ));
    }
    let (pages, width) = (&meta.library.pages, q.w.unwrap_or(240).clamp(1, 960));
    // Comic Vine's originals can be many megabytes; it has smaller copies
    let smaller = url
        .as_str()
        .replace("/uploads/original/", "/uploads/scale_large/");
    if width <= 480
        && smaller != url.as_str()
        && let Ok(image) = pages.remote(&smaller, width).await
    {
        return Ok(catalog::send(image));
    }
    Ok(catalog::send(pages.remote(url.as_str(), width).await?))
}

#[derive(Deserialize)]
struct Match {
    source_id: String,
}

/// Fix Match: say which run this really is.
#[post("/runs/{id}/match")]
async fn fix_match(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    id: web::Path<i64>,
    body: web::Json<Match>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let id = id.into_inner();
    let found = meta.run(&body.source_id, DAY, For::Person).await?;
    let books: Option<bool> = meta
        .db
        .read(move |c| {
            c.query_row("SELECT books FROM runs WHERE id = ?1", [id], |r| r.get(0))
                .optional()
        })
        .await?;
    match books {
        None => return Err(Error::NotFound("No such run".into())),
        Some(true) => {
            return Err(Error::BadRequest(
                "Collected editions aren't matched to a run".into(),
            ));
        }
        _ => {}
    }
    forget(&meta, id).await?;
    let run = meta.adopt(id, found, true, For::Person).await?;
    let series: i64 = meta
        .db
        .read(move |c| {
            c.query_row("SELECT series_id FROM runs WHERE id = ?1", [run], |r| {
                r.get(0)
            })
        })
        .await?;
    // Credits come in the background
    meta.library.scanned.send_modify(|n| *n += 1);
    Ok(HttpResponse::Ok().json(json!({ "run": run, "series": series })))
}

/// Take away what a wrong match brought.
async fn forget(meta: &Metadata, id: i64) -> Result<()> {
    meta.db
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute(
                "UPDATE runs SET source_id = NULL, description = NULL, cover_url = NULL, issue_count = NULL, ended = 0, refreshed_at = NULL WHERE id = ?1",
                [id],
            )?;
            tx.execute(
                "DELETE FROM credits WHERE issue_id IN (SELECT id FROM issues WHERE run_id = ?1 AND source_id IS NOT NULL)",
                [id],
            )?;
            tx.execute(
                "DELETE FROM issue_tags WHERE issue_id IN (SELECT id FROM issues WHERE run_id = ?1 AND source_id IS NOT NULL)",
                [id],
            )?;
            tx.execute(
                "UPDATE issues SET source_id = NULL, cover_url = NULL, detailed_at = NULL,
                    title = CASE WHEN instr(edited, ',title,') THEN title END,
                    description = CASE WHEN instr(edited, ',description,') THEN description END,
                    store_date = CASE WHEN instr(edited, ',store_date,') THEN store_date END
                 WHERE run_id = ?1 AND source_id IS NOT NULL",
                [id],
            )?;
            tx.execute(
                "DELETE FROM issues WHERE run_id = ?1 AND NOT EXISTS (SELECT 1 FROM files WHERE issue_id = issues.id)
                   AND NOT EXISTS (SELECT 1 FROM progress WHERE issue_id = issues.id)",
                [id],
            )?;
            tx.commit()
        })
        .await
}

/// Undo a wrong match and leave the run as its files have it.
#[post("/runs/{id}/unmatch")]
async fn unmatch(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let id = id.into_inner();
    forget(&meta, id).await?;
    meta.db
        .write(move |c| {
            let tx = c.transaction()?;
            tx.execute("UPDATE runs SET locked = 1 WHERE id = ?1", [id])?;
            tx.execute("DELETE FROM follows WHERE run_id = ?1", [id])?;
            store::prune(&tx)?;
            tx.commit()
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

#[post("/runs/{id}/refresh")]
async fn refresh(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    id: web::Path<i64>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    meta.refresh(id.into_inner(), For::Person).await?;
    Ok(HttpResponse::Ok().json(json!({ "success": true })))
}

/// Add a run there are no comics of yet, to follow it.
#[post("/metadata/add")]
async fn add(
    req: HttpRequest,
    meta: web::Data<Metadata>,
    body: web::Json<Match>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let found = meta.run(&body.source_id, DAY, For::Person).await?;
    let issues = meta.issues(&found.source_id, DAY, For::Person).await?;
    let (run, series): (i64, i64) = meta
        .db
        .write(move |c| {
            let tx = c.transaction()?;
            let here: Option<i64> = tx
                .query_row("SELECT id FROM runs WHERE source_id = ?1", [&found.source_id], |r| r.get(0))
                .optional()?;
            let run = match here {
                Some(id) => id,
                None => {
                    let series = store::series(&tx, &found.name, found.publisher.as_deref())?;
                    // Files may have made this very run already
                    let same: Option<i64> = tx
                        .query_row(
                            "SELECT id FROM runs WHERE series_id = ?1 AND year IS NOT NULL AND year IS ?2 AND books = 0 AND source_id IS NULL",
                            params![series, found.year],
                            |r| r.get(0),
                        )
                        .optional()?;
                    match same {
                        Some(id) => id,
                        None => store::make_run(&tx, series, &found.name, found.year, false)?,
                    }
                }
            };
            let run = super::matching::apply_run(&tx, run, &found, true)?;
            super::matching::apply_issues(&tx, run, &issues)?;
            let series = tx.query_row("SELECT series_id FROM runs WHERE id = ?1", [run], |r| r.get(0))?;
            tx.commit()?;
            Ok((run, series))
        })
        .await?;
    Ok(HttpResponse::Ok().json(json!({ "run": run, "series": series })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(search)
        .service(image)
        .service(discover::discover)
        .service(add)
        .service(fix_match)
        .service(unmatch)
        .service(refresh);
}
