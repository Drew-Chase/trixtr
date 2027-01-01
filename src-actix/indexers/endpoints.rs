//! `/api/indexers`: indexer settings, search and grabbing results.

use actix_web::{HttpRequest, HttpResponse, Responder, delete, get, post, put, web};
use serde::{Deserialize, Serialize};

use super::Indexers;
use super::newznab::{Caps, Query, SearchKind};
use crate::config::models::IndexerConfig;
use crate::config::save_config;
use crate::http_error::{Error, Result};
use crate::users::{self, Permission};

/// An indexer as the browser sees it: the API key is never sent.
#[derive(Debug, Serialize)]
pub struct RedactedIndexer {
    #[serde(flatten)]
    config: IndexerConfig,
    has_api_key: bool,
}

fn redact(cfg: IndexerConfig) -> RedactedIndexer {
    let has_api_key = !cfg.api_key.is_empty();
    RedactedIndexer {
        config: IndexerConfig {
            api_key: String::new(),
            ..cfg
        },
        has_api_key,
    }
}

/// Keep an indexer's saved key when the form leaves it empty, by id.
fn merge_keys(mut incoming: Vec<IndexerConfig>, saved: &[IndexerConfig]) -> Vec<IndexerConfig> {
    for ix in &mut incoming {
        if ix.api_key.is_empty()
            && let Some(prev) = saved.iter().find(|s| s.id == ix.id)
        {
            ix.api_key = prev.api_key.clone();
        }
    }
    incoming
}

fn validate(ix: &IndexerConfig) -> Result<()> {
    if ix.name.trim().is_empty() {
        return Err(Error::BadRequest("Every indexer needs a name".into()));
    }
    let url = reqwest::Url::parse(ix.url.trim())
        .map_err(|_| Error::BadRequest(format!("{}: the URL isn't valid", ix.name)))?;
    if !matches!(url.scheme(), "http" | "https") {
        return Err(Error::BadRequest(format!(
            "{}: the URL must start with http:// or https://",
            ix.name
        )));
    }
    Ok(())
}

#[get("")]
async fn list(req: HttpRequest, ix: web::Data<Indexers>) -> Result<impl Responder> {
    users::require(&req, Permission::SettingsManage).await?;
    Ok(HttpResponse::Ok().json(ix.list().into_iter().map(redact).collect::<Vec<_>>()))
}

#[put("")]
async fn update(
    req: HttpRequest,
    ix: web::Data<Indexers>,
    body: web::Json<Vec<IndexerConfig>>,
) -> Result<impl Responder> {
    users::require(&req, Permission::SettingsManage).await?;
    let mut incoming = body.into_inner();
    if incoming.len() > 100 {
        return Err(Error::BadRequest("Too many indexers".into()));
    }
    let mut ids = std::collections::HashSet::new();
    for i in &mut incoming {
        validate(i)?;
        if i.id.is_empty() || !ids.insert(i.id.clone()) {
            i.id = uuid::Uuid::new_v4().to_string();
            ids.insert(i.id.clone());
        }
        i.url = i.url.trim().trim_end_matches('/').to_string();
    }
    let changed: Vec<IndexerConfig>;
    {
        let mut cfg = ix
            .config
            .write()
            .map_err(|e| color_eyre::eyre::eyre!("Lock error: {e}"))?;
        let saved = cfg.indexers.clone();
        cfg.indexers = merge_keys(incoming, &saved);
        save_config(&cfg)?;
        // Anything whose address or key changed gets a clean slate.
        changed = cfg
            .indexers
            .iter()
            .filter(|n| {
                saved.iter().find(|s| s.id == n.id).is_none_or(|s| {
                    s.url != n.url || s.api_path != n.api_path || s.api_key != n.api_key
                })
            })
            .cloned()
            .collect();
    }
    ix.feeds.clear();
    for c in changed {
        ix.reset_health(&c.id).await?;
        let id = c.id.clone();
        ix.db
            .write(move |db| {
                db.execute("DELETE FROM indexer_caps WHERE indexer_id = ?1", [id])
                    .map(|_| ())
            })
            .await?;
    }
    Ok(HttpResponse::Ok().json(ix.list().into_iter().map(redact).collect::<Vec<_>>()))
}

#[derive(Serialize)]
struct TestResult {
    caps: Caps,
}

/// Try an indexer's settings (the saved key when the form's is empty) by
/// fetching its capabilities.
#[post("/test")]
async fn test(
    req: HttpRequest,
    ix: web::Data<Indexers>,
    body: web::Json<IndexerConfig>,
) -> Result<impl Responder> {
    users::require(&req, Permission::SettingsManage).await?;
    let mut cfg = body.into_inner();
    validate(&cfg)?;
    if cfg.api_key.is_empty()
        && let Ok(saved) = ix.get(&cfg.id)
    {
        cfg.api_key = saved.api_key;
    }
    // Don't store caps for unsaved settings.
    let body = ix
        .call(&cfg, vec![("t".into(), "caps".into())])
        .await
        .map_err(Error::UpstreamError)?;
    let caps =
        super::newznab::parse_caps(&body).map_err(|e| Error::UpstreamError(e.to_string()))?;
    // A search proves the key works; caps alone often doesn't need one.
    let probe = ix
        .call(
            &cfg,
            vec![("t".into(), "search".into()), ("limit".into(), "1".into())],
        )
        .await;
    if let Err(e) = probe.and_then(|b| {
        super::newznab::parse_results(&b)
            .map(|_| ())
            .map_err(|e| e.to_string())
    }) {
        return Err(Error::UpstreamError(e));
    }
    Ok(HttpResponse::Ok().json(TestResult { caps }))
}

#[post("/{id}/caps")]
async fn refresh_caps(
    req: HttpRequest,
    ix: web::Data<Indexers>,
    id: web::Path<String>,
) -> Result<impl Responder> {
    users::require(&req, Permission::SettingsManage).await?;
    let cfg = ix.get(&id)?;
    Ok(HttpResponse::Ok().json(ix.refresh_caps(&cfg).await?))
}

/// Clear an indexer's failure back-off.
#[delete("/{id}/failures")]
async fn reset(
    req: HttpRequest,
    ix: web::Data<Indexers>,
    id: web::Path<String>,
) -> Result<impl Responder> {
    users::require(&req, Permission::SettingsManage).await?;
    ix.get(&id)?;
    ix.reset_health(&id).await?;
    Ok(HttpResponse::NoContent().finish())
}

#[derive(Serialize)]
struct IndexerSummary {
    id: String,
    name: String,
    enabled: bool,
    priority: u32,
    status: super::IndexerStatus,
    api_limit: Option<u32>,
    grab_limit: Option<u32>,
}

/// Every indexer with its health and today's use (no settings).
#[get("/status")]
async fn indexer_status(req: HttpRequest, ix: web::Data<Indexers>) -> Result<impl Responder> {
    users::require(&req, Permission::IndexersSearch).await?;
    let all = ix.status().await?;
    let out: Vec<IndexerSummary> =
        ix.list()
            .into_iter()
            .map(|c| IndexerSummary {
                status: all.iter().find(|s| s.id == c.id).cloned().unwrap_or(
                    super::IndexerStatus {
                        id: c.id.clone(),
                        ..Default::default()
                    },
                ),
                id: c.id,
                name: c.name,
                enabled: c.enabled,
                priority: c.priority,
                api_limit: c.api_limit,
                grab_limit: c.grab_limit,
            })
            .collect();
    Ok(HttpResponse::Ok().json(out))
}

#[derive(Deserialize)]
struct SearchParams {
    #[serde(flatten)]
    query: Query,
    /// Comma-separated indexer ids; all enabled ones when absent.
    indexers: Option<String>,
    /// Comma-separated category ids.
    cat: Option<String>,
}

#[derive(Serialize)]
struct SearchResponse {
    results: Vec<super::SearchResult>,
    indexers: Vec<super::IndexerOutcome>,
}

#[get("/search")]
async fn search(
    req: HttpRequest,
    ix: web::Data<Indexers>,
    params: web::Query<SearchParams>,
) -> Result<impl Responder> {
    users::require(&req, Permission::IndexersSearch).await?;
    let SearchParams {
        mut query,
        indexers,
        cat,
    } = params.into_inner();
    query.q = query
        .q
        .map(|q| q.trim().to_string())
        .filter(|q| !q.is_empty());
    if let Some(q) = &query.q
        && q.len() > 300
    {
        return Err(Error::BadRequest("The search is too long".into()));
    }
    if let Some(cat) = cat {
        query.categories = cat
            .split(',')
            .filter_map(|c| c.trim().parse().ok())
            .collect();
    }
    if query.q.is_none()
        && query.imdbid.is_none()
        && query.tvdbid.is_none()
        && query.tmdbid.is_none()
    {
        return Err(Error::BadRequest("Enter something to search for".into()));
    }
    if query.kind.is_none() {
        query.kind = Some(SearchKind::Search);
    }
    let only = indexers.map(|s| {
        s.split(',')
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect()
    });
    if ix.list().iter().all(|i| !i.enabled) {
        return Err(Error::ServiceUnavailable("No indexers are set up".into()));
    }
    let (results, indexers) = ix.search(query, only, super::Purpose::Interactive).await;
    Ok(HttpResponse::Ok().json(SearchResponse { results, indexers }))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(
        web::scope("/indexers")
            .service(indexer_status)
            .configure(super::stats::configure)
            .service(search)
            .service(test)
            .service(list)
            .service(update)
            .service(refresh_caps)
            .service(reset),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ix(id: &str, key: &str) -> IndexerConfig {
        IndexerConfig {
            id: id.into(),
            name: id.into(),
            url: "https://x".into(),
            api_key: key.into(),
            ..Default::default()
        }
    }

    #[test]
    fn keys_are_hidden_and_kept() {
        let r = serde_json::to_value(redact(ix("a", "secret"))).unwrap();
        assert_eq!(r["api_key"], "");
        assert_eq!(r["has_api_key"], true);
        let merged = merge_keys(vec![ix("a", ""), ix("b", "")], &[ix("a", "secret")]);
        assert_eq!(merged[0].api_key, "secret");
        assert_eq!(merged[1].api_key, "");
    }
}
