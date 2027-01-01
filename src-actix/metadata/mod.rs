//! What the comic databases know: Comic Vine first, Metron second.
//!
//! - `lane`: keeps to their limits
//! - `comicvine`, `metron`: reading their answers
//! - `matching`: which run a comic belongs to, and filling the library in
//! - `discover`: what just came out and what is coming, for the home page
//! - `endpoints`: search, Fix Match and adding series (`/api`)
//!
//! Every answer is kept in the database, so nothing is asked twice.

pub mod comicvine;
pub mod discover;
pub mod endpoints;
pub mod lane;
pub mod matching;
pub mod metron;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tracing::debug;

use crate::comics::filename::key;
use crate::config::SharedConfig;
use crate::config::models::MetadataConfig;
use crate::db::Db;
use crate::http_error::{Error, Result, scrub_secrets};
use crate::library::Library;
use crate::library::store::now;
use lane::{For, Lane, Limits};

const DAY: i64 = 86_400;
/// What is asked of Comic Vine about a run.
const RUN_FIELDS: &str = "id,name,start_year,publisher,count_of_issues,image,description,deck";

/// A run as a comic database lists it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct FoundRun {
    pub source_id: String,
    pub name: String,
    pub year: Option<i32>,
    pub publisher: Option<String>,
    pub issue_count: Option<i64>,
    pub cover_url: Option<String>,
    pub description: Option<String>,
    /// None: the database doesn't say.
    pub ended: Option<bool>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct FoundIssue {
    pub source_id: String,
    pub number: String,
    pub title: Option<String>,
    pub cover_date: Option<String>,
    pub store_date: Option<String>,
    pub cover_url: Option<String>,
    pub description: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Details {
    pub description: Option<String>,
    /// The run it belongs to.
    pub run: Option<String>,
    /// (name, role)
    pub credits: Vec<(String, String)>,
    /// (kind, name)
    pub tags: Vec<(&'static str, String)>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    ComicVine,
    Metron,
}

/// "cv:796" as its source and number there.
pub fn split_id(id: &str) -> Result<(Source, u64)> {
    let bad = || Error::BadRequest("That isn't an id of a comic database".into());
    let (source, n) = id.split_once(':').ok_or_else(bad)?;
    let n = n.parse().map_err(|_| bad())?;
    match source {
        "cv" => Ok((Source::ComicVine, n)),
        "metron" => Ok((Source::Metron, n)),
        _ => Err(bad()),
    }
}

/// Shared as `web::Data<Metadata>`.
#[derive(Clone)]
pub struct Metadata {
    pub(crate) db: Db,
    pub(crate) config: SharedConfig,
    pub(crate) library: Library,
    http: reqwest::Client,
    lanes: Arc<(Lane, Lane)>,
    urls: (String, String),
    discover_task: Arc<crate::tasks::Task>,
    /// Why Discover could not be made, until it is tried again.
    discover_error: Arc<Mutex<Option<String>>>,
}

/// Whether every word is somewhere in the name, however either is punctuated:
/// "batman off world" fits "Batman: Off-World".
fn has_words(name: &str, words: &str) -> bool {
    let name = key(name);
    words
        .split(|c: char| !(c.is_alphanumeric() || c == '\'' || c == '’'))
        .map(key)
        .all(|w| w == "the" || name.contains(&w))
}

impl Metadata {
    pub fn new(config: SharedConfig, db: Db, library: Library) -> Self {
        Self::at(config, db, library, comicvine::URL, metron::URL)
    }

    pub fn at(config: SharedConfig, db: Db, library: Library, cv: &str, metron: &str) -> Self {
        // No waiting for the made-up servers of tests
        let gap = |ms| Duration::from_millis(if cfg!(test) { 0 } else { ms });
        Self {
            db,
            config,
            library,
            http: reqwest::Client::builder()
                .user_agent(concat!("Trixtr/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(60))
                .build()
                .unwrap_or_default(),
            lanes: Arc::new((
                Lane::new(
                    "Comic Vine",
                    Limits {
                        gap: gap(1100),
                        most: 190,
                        window: Duration::from_secs(3600),
                        kept: 40,
                    },
                ),
                Lane::new(
                    "Metron",
                    Limits {
                        gap: gap(3100),
                        most: 4800,
                        window: Duration::from_secs(86_400),
                        kept: 300,
                    },
                ),
            )),
            urls: (cv.into(), metron.into()),
            discover_task: crate::tasks::register(
                "discover",
                "Discover",
                "Reads what just came out and what is coming for the home page",
                true,
            ),
            discover_error: Arc::default(),
        }
    }

    fn settings(&self) -> MetadataConfig {
        self.config
            .read()
            .map(|c| c.metadata.clone())
            .unwrap_or_default()
    }

    /// The databases that are set up, in order of preference.
    pub fn sources(&self) -> Vec<Source> {
        let s = self.settings();
        let mut out = Vec::new();
        if !s.comicvine_key.is_empty() {
            out.push(Source::ComicVine);
        }
        if !s.metron_username.is_empty() && !s.metron_password.is_empty() {
            out.push(Source::Metron);
        }
        out
    }

    /// An answer, from the cache when it is at most `fresh` seconds old.
    async fn ask(
        &self,
        source: Source,
        kind: &'static str,
        path: &str,
        query: &[(&str, String)],
        fresh: i64,
        who: For,
    ) -> Result<Value> {
        let key = format!(
            "{source:?}{path}?{}",
            query
                .iter()
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&")
        );
        let stored: Option<String> = {
            let key = key.clone();
            self.db
                .read(move |c| {
                    c.query_row(
                        "SELECT body FROM metadata_cache WHERE key = ?1 AND fetched_at > ?2",
                        params![key, now() - fresh],
                        |r| r.get(0),
                    )
                    .optional()
                })
                .await?
        };
        if let Some(v) = stored.and_then(|s| serde_json::from_str(&s).ok()) {
            return Ok(v);
        }
        let value = self.fetch(source, kind, path, query, who).await?;
        let body = value.to_string();
        self.db
            .write(move |c| {
                c.execute(
                    "INSERT INTO metadata_cache (key, body, fetched_at) VALUES (?1, ?2, ?3)
                     ON CONFLICT (key) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
                    params![key, body, now()],
                )
                .map(|_| ())
            })
            .await?;
        Ok(value)
    }

    async fn fetch(
        &self,
        source: Source,
        kind: &'static str,
        path: &str,
        query: &[(&str, String)],
        who: For,
    ) -> Result<Value> {
        let s = self.settings();
        let (lane, base, name) = match source {
            Source::ComicVine => (&self.lanes.0, &self.urls.0, "Comic Vine"),
            Source::Metron => (&self.lanes.1, &self.urls.1, "Metron"),
        };
        if !self.sources().contains(&source) {
            return Err(Error::BadRequest(format!(
                "{name} isn't set up in the settings"
            )));
        }
        lane.turn(kind, who).await?;
        debug!("Asking {name} for {path}");
        let failed = |e: String| Error::UpstreamError(format!("{name}: {}", scrub_secrets(&e)));
        let mut request = self.http.get(format!("{base}{path}")).query(query);
        request = match source {
            Source::ComicVine => {
                request.query(&[("api_key", s.comicvine_key.as_str()), ("format", "json")])
            }
            Source::Metron => request.basic_auth(s.metron_username, Some(s.metron_password)),
        };
        let resp = request.send().await.map_err(|e| {
            // reqwest's errors carry the whole address, with the key in it
            failed(if e.is_timeout() {
                "it took too long to answer".into()
            } else {
                e.without_url().to_string()
            })
        })?;
        let status = resp.status();
        if matches!(status.as_u16(), 420 | 429) {
            let wait = resp
                .headers()
                .get("retry-after")
                .and_then(|v| v.to_str().ok()?.parse().ok())
                .unwrap_or(900u64)
                .clamp(5, 86_400);
            lane.block(Duration::from_secs(wait)).await;
            return Err(Error::TooManyRequests(format!(
                "{name} asks to wait {} min",
                wait / 60 + 1
            )));
        }
        if matches!(status.as_u16(), 401 | 403) {
            return Err(failed("it refused the sign-in; check the settings".into()));
        }
        if status.as_u16() == 404 {
            return Err(Error::NotFound(format!("{name} doesn't have that")));
        }
        if !status.is_success() {
            return Err(failed(format!("it answered {status}")));
        }
        let body = resp
            .bytes()
            .await
            .map_err(|e| failed(e.without_url().to_string()))?;
        let value: Value =
            serde_json::from_slice(&body).map_err(|_| failed("its answer made no sense".into()))?;
        if source == Source::ComicVine {
            match value["status_code"].as_i64() {
                Some(1) => {}
                Some(100) => {
                    return Err(failed("it refused the API key; check the settings".into()));
                }
                Some(101) => return Err(Error::NotFound(format!("{name} doesn't have that"))),
                Some(107) => {
                    lane.block(Duration::from_secs(900)).await;
                    return Err(Error::TooManyRequests(format!(
                        "{name} asks to wait a while"
                    )));
                }
                _ => {
                    return Err(failed(
                        value["error"].as_str().unwrap_or("it failed").into(),
                    ));
                }
            }
        }
        Ok(value)
    }

    /// Every page of a list, up to `most` of them.
    #[allow(clippy::too_many_arguments)]
    async fn list(
        &self,
        source: Source,
        kind: &'static str,
        path: &str,
        query: &[(&str, String)],
        most: usize,
        fresh: i64,
        who: For,
    ) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        for page in 0..most {
            let mut query = query.to_vec();
            match source {
                Source::ComicVine => {
                    query.push(("limit", comicvine::PAGE.to_string()));
                    query.push(("offset", (page * comicvine::PAGE).to_string()));
                }
                Source::Metron => query.push(("page", (page + 1).to_string())),
            }
            let answer = self.ask(source, kind, path, &query, fresh, who).await?;
            let found = answer["results"].as_array().cloned().unwrap_or_default();
            let got = found.len();
            out.extend(found);
            let more = match source {
                Source::ComicVine => {
                    got == comicvine::PAGE
                        && answer["number_of_total_results"].as_u64().unwrap_or(0)
                            > out.len() as u64
                }
                Source::Metron => answer["next"].is_string(),
            };
            if !more {
                break;
            }
        }
        Ok(out)
    }

    /// Whether the sign-in works: asks for something small, past the cache.
    pub async fn check(&self, source: Source, who: For) -> Result<usize> {
        let (kind, path, query) = match source {
            Source::ComicVine => (
                "volumes",
                "/volumes/",
                [("filter", "name:Saga"), ("limit", "1")],
            ),
            Source::Metron => ("series", "/series/", [("name", "Saga"), ("page", "1")]),
        };
        let query = query.map(|(k, v)| (k, v.to_string()));
        let answer = self.fetch(source, kind, path, &query, who).await?;
        Ok(answer["results"].as_array().map_or(0, Vec::len))
    }

    /// What someone typed, by its words. Comic Vine's filters want the very
    /// text of the name, punctuation and all; its search doesn't.
    pub async fn search_runs(&self, source: Source, text: &str, who: For) -> Result<Vec<FoundRun>> {
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() {
            return Ok(Vec::new());
        }
        if source == Source::ComicVine {
            let query = [
                ("query", text.clone()),
                ("resources", "volume".to_string()),
                ("limit", comicvine::PAGE.to_string()),
                ("page", "1".to_string()),
                ("field_list", RUN_FIELDS.to_string()),
            ];
            let answer = self
                .ask(source, "search", "/search/", &query, 7 * DAY, who)
                .await?;
            let mut found: Vec<FoundRun> = answer["results"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(comicvine::run)
                .collect();
            // It also lists what has just one of the words
            if found.iter().any(|f| has_words(&f.name, &text)) {
                found.retain(|f| has_words(&f.name, &text));
            } else {
                found.truncate(20);
            }
            return Ok(found);
        }
        let found = self.named_runs(source, &text, who).await?;
        if !found.is_empty() {
            return Ok(found);
        }
        let Some(longest) = text
            .split(|c: char| !c.is_alphanumeric())
            .max_by_key(|w| w.len())
            .filter(|w| *w != text)
        else {
            return Ok(found);
        };
        let mut found = self.named_runs(source, longest, who).await?;
        found.retain(|f| has_words(&f.name, &text));
        Ok(found)
    }

    /// Every run of that name, for matching.
    pub async fn find_runs(&self, source: Source, name: &str, who: For) -> Result<Vec<FoundRun>> {
        let mut found = self.named_runs(source, name, who).await?;
        let wanted = key(name);
        if !found.iter().any(|f| key(&f.name) == wanted) {
            found.extend(self.search_runs(source, name, who).await?);
        }
        Ok(found)
    }

    /// Runs with this text in their name.
    async fn named_runs(&self, source: Source, name: &str, who: For) -> Result<Vec<FoundRun>> {
        // Commas split filters there
        let name = name.replace([',', ':', '|'], " ");
        let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
        if name.is_empty() {
            return Ok(Vec::new());
        }
        let found = match source {
            Source::ComicVine => {
                let query = [
                    ("filter", format!("name:{name}")),
                    ("field_list", RUN_FIELDS.into()),
                ];
                self.list(source, "volumes", "/volumes/", &query, 4, 7 * DAY, who)
                    .await?
                    .iter()
                    .filter_map(comicvine::run)
                    .collect()
            }
            Source::Metron => self
                .list(
                    source,
                    "series",
                    "/series/",
                    &[("name", name)],
                    3,
                    7 * DAY,
                    who,
                )
                .await?
                .iter()
                .filter_map(metron::run)
                .collect(),
        };
        Ok(found)
    }

    pub async fn run(&self, id: &str, fresh: i64, who: For) -> Result<FoundRun> {
        let (source, n) = split_id(id)?;
        let found = match source {
            Source::ComicVine => {
                let query = [("field_list", RUN_FIELDS.to_string())];
                let v = self
                    .ask(
                        source,
                        "volume",
                        &format!("/volume/4050-{n}/"),
                        &query,
                        fresh,
                        who,
                    )
                    .await?;
                comicvine::run(&v["results"])
            }
            Source::Metron => metron::run(
                &self
                    .ask(source, "series", &format!("/series/{n}/"), &[], fresh, who)
                    .await?,
            ),
        };
        found.ok_or_else(|| Error::NotFound("The comic database doesn't have that run".into()))
    }

    /// Every issue of a run.
    pub async fn issues(&self, run: &str, fresh: i64, who: For) -> Result<Vec<FoundIssue>> {
        let (source, n) = split_id(run)?;
        Ok(match source {
            Source::ComicVine => {
                let query = [
                    ("filter", format!("volume:{n}")),
                    ("sort", "cover_date:asc".to_string()),
                    (
                        "field_list",
                        "id,issue_number,name,cover_date,store_date,image,description".into(),
                    ),
                ];
                self.list(source, "issues", "/issues/", &query, 20, fresh, who)
                    .await?
                    .iter()
                    .filter_map(comicvine::issue)
                    .collect()
            }
            Source::Metron => self
                .list(
                    source,
                    "issues",
                    "/issue/",
                    &[("series_id", n.to_string())],
                    20,
                    fresh,
                    who,
                )
                .await?
                .iter()
                .filter_map(metron::issue)
                .collect(),
        })
    }

    /// Credits, characters and story arcs of one issue.
    pub async fn details(&self, issue: &str, who: For) -> Result<Details> {
        let (source, n) = split_id(issue)?;
        Ok(match source {
            Source::ComicVine => {
                let query = [(
                    "field_list",
                    "id,volume,description,person_credits,character_credits,story_arc_credits"
                        .to_string(),
                )];
                let v = self
                    .ask(
                        source,
                        "issue",
                        &format!("/issue/4000-{n}/"),
                        &query,
                        90 * DAY,
                        who,
                    )
                    .await?;
                comicvine::details(&v["results"])
            }
            Source::Metron => metron::details(
                &self
                    .ask(source, "issue", &format!("/issue/{n}/"), &[], 90 * DAY, who)
                    .await?,
            ),
        })
    }
}
