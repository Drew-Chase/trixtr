//! Following runs: knowing what is missing, finding it with the indexers,
//! downloading it, and filing what comes in.
//!
//! - `score`: is this release the issue?
//! - `import`: finished downloads into the library
//! - `endpoints`: `/api`
//!
//! Only releases that are surely right are taken without asking. The rest
//! wait for someone's yes.

pub mod endpoints;
pub mod import;
pub mod score;

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use tracing::{info, warn};

use crate::comics::filename::{key, parse_name};
use crate::config::SharedConfig;
use crate::config::models::FollowConfig;
use crate::db::Db;
use crate::http_error::{Error, Result};
use crate::indexers::newznab::{Query, SearchKind};
use crate::indexers::{IndexerOutcome, Indexers, Purpose, SearchResult};
use crate::library::Library;
use crate::library::store::now;
use crate::usenet::Usenet;
use crate::usenet::queue::NewJob;
use score::{Score, Target};

const DAY: i64 = 86_400;
/// Between the searches for issues that were just added.
const BREATH: Duration = Duration::from_millis(if cfg!(test) { 0 } else { 2000 });
/// Releases below this aren't even worth asking about.
const WORTH_ASKING: i64 = 50;

/// Shared as `web::Data<Acquire>`.
#[derive(Clone)]
pub struct Acquire {
    pub(crate) db: Db,
    pub(crate) config: SharedConfig,
    pub(crate) library: Library,
    pub(crate) indexers: Indexers,
    pub(crate) usenet: Usenet,
    /// Rung when there are issues nobody looked for yet.
    added: Arc<tokio::sync::Notify>,
    /// The issue being looked for right now.
    looking: Arc<Mutex<Option<i64>>>,
}

/// What looking for an issue came to.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "result", rename_all = "lowercase")]
pub enum Found {
    /// It is downloading.
    Grabbed {
        title: String,
    },
    /// Releases wait for a yes.
    Asked {
        count: usize,
    },
    Nothing,
}

/// Bring the list of wanted issues up to date: what followed runs are
/// missing comes on it, and what arrived goes off it.
pub fn update_wanted(c: &Connection) -> rusqlite::Result<()> {
    let today = chrono::Utc::now();
    // Without a shop date, the cover's is about two months late
    let (shop, cover) = (
        today.format("%Y-%m-%d").to_string(),
        (today + chrono::Duration::days(60))
            .format("%Y-%m-%d")
            .to_string(),
    );
    c.execute(
        "INSERT INTO wanted (issue_id, added_at)
         SELECT i.id, ?1 FROM issues i JOIN follows f ON f.run_id = i.run_id
         WHERE i.kind = 'issue' AND i.source_id IS NOT NULL
           AND NOT EXISTS (SELECT 1 FROM files WHERE issue_id = i.id AND state = 'ok')
           AND CASE WHEN i.store_date IS NOT NULL THEN i.store_date <= ?2
                    WHEN i.cover_date IS NOT NULL THEN i.cover_date <= ?3
                    -- Nobody noted when it came out, but the run is over
                    ELSE f.backlog = 1 AND (SELECT ended FROM runs WHERE id = i.run_id) END
           AND (f.backlog = 1 OR COALESCE(i.store_date, i.cover_date) >= date(f.added_at, 'unixepoch', '-7 days'))
         ON CONFLICT DO NOTHING",
        params![now(), shop, cover],
    )?;
    c.execute(
        "DELETE FROM wanted WHERE EXISTS (SELECT 1 FROM files WHERE issue_id = wanted.issue_id AND state = 'ok')",
        [],
    )?;
    Ok(())
}

/// An error when not a single indexer answered: then nothing is known about
/// what there is.
fn answered(outcomes: &[IndexerOutcome]) -> Result<()> {
    if outcomes.iter().any(|o| o.status == "ok") {
        return Ok(());
    }
    Err(Error::ServiceUnavailable(
        outcomes
            .iter()
            .find_map(|o| Some(format!("{}: {}", o.name, o.message.as_ref()?)))
            .unwrap_or_else(|| "No indexer could be searched".into()),
    ))
}

impl Acquire {
    pub fn new(
        config: SharedConfig,
        db: Db,
        library: Library,
        indexers: Indexers,
        usenet: Usenet,
    ) -> Self {
        Self {
            db,
            config,
            library,
            indexers,
            usenet,
            added: Arc::default(),
            looking: Arc::default(),
        }
    }

    /// Look for what was just added, without waiting for its turn.
    pub fn start_looking(&self) {
        self.added.notify_one();
    }

    fn set_looking(&self, issue: Option<i64>) {
        if let Ok(mut now) = self.looking.lock() {
            *now = issue;
        }
    }

    fn settings(&self) -> FollowConfig {
        self.config
            .read()
            .map(|c| c.follow.clone())
            .unwrap_or_default()
    }

    pub async fn target(&self, issue: i64) -> Result<Option<Target>> {
        self.db.read(move |c| Target::load(c, issue)).await
    }

    /// Ask the indexers for one issue, and judge what they have.
    /// It fails when not one of them answered.
    pub async fn look(
        &self,
        target: &Target,
        purpose: Purpose,
    ) -> Result<Vec<(SearchResult, Score)>> {
        let mut all: Vec<(SearchResult, Score)> = Vec::new();
        for q in target.searches() {
            let query = Query {
                q: Some(q),
                kind: Some(SearchKind::Search),
                ..Default::default()
            };
            let (results, outcomes) = self.indexers.search(query, None, purpose).await;
            answered(&outcomes)?;
            for r in results {
                if all.iter().any(|(a, _)| {
                    a.release.title == r.release.title && a.indexer_id == r.indexer_id
                }) {
                    continue;
                }
                let s = score::judge(target, &r.release.title, r.release.size);
                all.push((r, s));
            }
            // The second way of writing the number is for when the first fails
            if all.iter().any(|(_, s)| s.rejected.is_none()) {
                break;
            }
        }
        all.sort_by_key(|(r, s)| {
            (
                s.rejected.is_some(),
                std::cmp::Reverse(s.score),
                std::cmp::Reverse(r.release.grabs),
            )
        });
        Ok(all)
    }

    /// Download a release for an issue, or for whatever it turns out to be.
    /// Every download that isn't filed yet, with the issue it is for. Once it
    /// left the queue it is being filed, or waits for someone to look at it.
    pub async fn downloading(&self) -> Result<Vec<Value>> {
        let rows: Vec<(String, Option<i64>, String)> = self
            .db
            .read(|c| {
                c.prepare("SELECT job_id, issue_id, state FROM imports WHERE state IN ('downloading', 'review')")?
                    .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
                    .collect()
            })
            .await?;
        let (_, queue) = self.usenet.queue_list()?;
        Ok(rows
            .into_iter()
            .map(|(job, issue, state)| match queue.iter().find(|j| j.id == job) {
                Some(j) => json!({ "job": job, "issue": issue, "status": j.status, "progress": j.progress, "eta": j.eta }),
                None => {
                    let status = if state == "review" { "review" } else { "filing" };
                    json!({ "job": job, "issue": issue, "status": status, "progress": 100.0, "eta": null })
                }
            })
            .collect())
    }

    pub async fn grab(
        &self,
        issue: Option<i64>,
        indexer: &str,
        title: &str,
        link: &str,
    ) -> Result<String> {
        let data = self.indexers.fetch_link(indexer, title, link).await?;
        let job = self
            .usenet
            .add_job(NewJob {
                data,
                name: Some(title.to_string()),
                filename: None,
                category: None,
                priority: None,
                password: None,
                paused: false,
                source: "indexer".into(),
            })
            .await?;
        let (id, title) = (job.clone(), title.to_string());
        self.db
            .write(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    "INSERT INTO imports (job_id, issue_id, title, created_at, updated_at) VALUES (?1, ?2, ?3, ?4, ?4)
                     ON CONFLICT (job_id) DO UPDATE SET issue_id = excluded.issue_id, title = excluded.title",
                    params![id, issue, title, now()],
                )?;
                if let Some(issue) = issue {
                    tx.execute(
                        "INSERT INTO wanted (issue_id, state, added_at) VALUES (?1, 'downloading', ?2)
                         ON CONFLICT (issue_id) DO UPDATE SET state = 'downloading', note = NULL",
                        [issue, now()],
                    )?;
                    tx.execute("UPDATE candidates SET state = 'taken' WHERE issue_id = ?1 AND title = ?2", params![issue, title])?;
                }
                tx.commit()
            })
            .await?;
        Ok(job)
    }

    /// Take the best of these releases when it is sure, or put them up for
    /// someone to decide.
    async fn consider(&self, issue: i64, mut found: Vec<(SearchResult, Score)>) -> Result<Found> {
        found.retain(|(_, s)| s.rejected.is_none() && s.score >= WORTH_ASKING);
        found.sort_by_key(|(_, s)| std::cmp::Reverse(s.score));
        // What failed or was turned down before isn't tried again
        let before: Vec<String> = self
            .db
            .read(move |c| {
                c.prepare(
                    "SELECT title FROM candidates WHERE issue_id = ?1 AND state <> 'waiting'",
                )?
                .query_map([issue], |r| r.get(0))?
                .collect()
            })
            .await?;
        found.retain(|(r, _)| !before.contains(&r.release.title));
        let sure = self.settings().auto_score;
        for (r, s) in found.iter().filter(|(_, s)| s.score >= sure).take(3) {
            self.remember(issue, r, s).await?;
            match self
                .grab(
                    Some(issue),
                    &r.indexer_id,
                    &r.release.title,
                    &r.release.link,
                )
                .await
            {
                Ok(_) => {
                    info!("Downloading \"{}\"", r.release.title);
                    return Ok(Found::Grabbed {
                        title: r.release.title.clone(),
                    });
                }
                Err(e) => {
                    // The next one may do; this one can still be tried by hand
                    warn!("Could not download \"{}\": {e}", r.release.title);
                    let note = e.to_string();
                    self.db
                        .write(move |c| {
                            c.execute(
                                "UPDATE wanted SET note = ?2 WHERE issue_id = ?1",
                                params![issue, note],
                            )
                            .map(|_| ())
                        })
                        .await?;
                }
            }
        }
        let asked: Vec<_> = found.iter().take(5).collect();
        for (r, s) in &asked {
            self.remember(issue, r, s).await?;
        }
        Ok(if asked.is_empty() {
            Found::Nothing
        } else {
            Found::Asked { count: asked.len() }
        })
    }

    async fn remember(&self, issue: i64, r: &SearchResult, s: &Score) -> Result<()> {
        let (r, s) = (r.clone(), s.clone());
        self.db
            .write(move |c| {
                c.execute(
                    "INSERT INTO candidates (issue_id, title, indexer_id, indexer, link, size, posted, score, reasons, created_at)
                     VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)
                     ON CONFLICT (issue_id, title) DO UPDATE SET indexer_id = excluded.indexer_id, indexer = excluded.indexer,
                        link = excluded.link, score = excluded.score, reasons = excluded.reasons",
                    params![
                        issue, r.release.title, r.indexer_id, r.indexer, r.release.link, r.release.size as i64,
                        r.release.published, s.score, s.reasons.join(", "), now()
                    ],
                )
                .map(|_| ())
            })
            .await
    }

    /// Followed issues nobody looked for yet, or whose download failed, the
    /// first of each run first.
    async fn fresh(&self, run: Option<i64>) -> Result<Vec<(i64, i64)>> {
        self.db
            .read(move |c| {
                c.prepare(
                    "SELECT w.issue_id, i.run_id FROM wanted w JOIN issues i ON i.id = w.issue_id
                     WHERE w.state = 'wanted' AND w.searched_at IS NULL AND (?1 IS NULL OR i.run_id = ?1)
                       AND NOT EXISTS (SELECT 1 FROM candidates WHERE issue_id = w.issue_id AND state = 'waiting')
                     ORDER BY w.added_at DESC, i.run_id, i.sort, i.id",
                )?
                .query_map([run], |r| Ok((r.get(0)?, r.get(1)?)))?
                .collect()
            })
            .await
    }

    /// One search by name can have many of a run's issues, which then need
    /// none of their own. Returns how many are downloading.
    async fn get_together(&self, run: i64) -> Result<usize> {
        let ids = self.fresh(Some(run)).await?;
        if ids.len() < 3 {
            return Ok(0);
        }
        let targets: Vec<Target> = self
            .db
            .read(move |c| {
                ids.into_iter()
                    .filter_map(|(id, _)| Target::load(c, id).transpose())
                    .collect()
            })
            .await?;
        let Some(name) = targets.first().and_then(Target::run_search) else {
            return Ok(0);
        };
        let query = Query {
            q: Some(name),
            kind: Some(SearchKind::Search),
            ..Default::default()
        };
        let (results, outcomes) = self.indexers.search(query, None, Purpose::Automatic).await;
        answered(&outcomes)?;
        let sure = self.settings().auto_score;
        let mut grabbed = 0;
        for t in &targets {
            let found: Vec<(SearchResult, Score)> = results
                .iter()
                .map(|r| (r, score::judge(t, &r.release.title, r.release.size)))
                .filter(|(_, s)| s.rejected.is_none() && s.score >= sure)
                .map(|(r, s)| (r.clone(), s))
                .collect();
            if found.is_empty() {
                continue;
            }
            if matches!(self.consider(t.issue, found).await?, Found::Grabbed { .. }) {
                grabbed += 1;
            }
        }
        Ok(grabbed)
    }

    /// Look for everything that was just added, one after the other. Stops
    /// when the indexers have had enough; the rest is tried again later.
    pub async fn get_fresh(&self) -> Result<usize> {
        let mut grabbed = 0;
        let mut together = std::collections::HashSet::new();
        while let Some((issue, run)) = self.fresh(None).await?.first().copied() {
            self.set_looking(Some(issue));
            if together.insert(run) {
                grabbed += self.get_together(run).await?;
                // It may have been among them
                continue;
            }
            if matches!(self.get(issue).await?, Found::Grabbed { .. }) {
                grabbed += 1;
            }
            tokio::time::sleep(BREATH).await;
        }
        Ok(grabbed)
    }

    /// How getting each wanted issue of a run goes, and what is in the way.
    pub async fn getting(&self, run: i64) -> Result<Value> {
        let looking = self.looking.lock().ok().and_then(|l| *l);
        let rows: Vec<(i64, String, bool, bool)> = self
            .db
            .read(move |c| {
                c.prepare(
                    "SELECT w.issue_id, w.state, w.searched_at IS NULL,
                            EXISTS (SELECT 1 FROM candidates WHERE issue_id = w.issue_id AND state = 'waiting')
                     FROM wanted w JOIN issues i ON i.id = w.issue_id WHERE i.run_id = ?1",
                )?
                .query_map([run], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
            })
            .await?;
        let issues: serde_json::Map<String, Value> = rows
            .into_iter()
            .map(|(id, state, fresh, asking)| {
                let now = match state.as_str() {
                    "wanted" if asking => "asking",
                    "wanted" if looking == Some(id) => "searching",
                    "wanted" if fresh => "queued",
                    "wanted" => "notfound",
                    other => other,
                };
                (id.to_string(), now.into())
            })
            .collect();
        let usenet = self
            .config
            .read()
            .is_ok_and(|c| c.usenet.enabled && c.usenet.servers.iter().any(|s| s.enabled));
        let indexers = self.indexers.list();
        let problem = if !usenet {
            Some("the downloader isn't set up")
        } else if indexers.iter().all(|i| !i.enabled) {
            Some("there is no indexer to search")
        } else if indexers.iter().all(|i| !i.enabled || !i.enable_automatic) {
            Some("no indexer may be searched automatically")
        } else if self.settings().daily_searches == 0 {
            Some("searching for missing issues is turned off")
        } else {
            None
        };
        Ok(json!({ "issues": issues, "problem": problem }))
    }

    /// Search for one issue now, and take what is surely it.
    pub async fn get(&self, issue: i64) -> Result<Found> {
        let Some(target) = self.target(issue).await? else {
            return Ok(Found::Nothing);
        };
        // Counts only when someone answered
        let found = self.look(&target, Purpose::Automatic).await?;
        self.db
            .write(move |c| {
                c.execute(
                    "INSERT INTO wanted (issue_id, added_at, searches, searched_at) VALUES (?1, ?2, 1, ?2)
                     ON CONFLICT (issue_id) DO UPDATE SET searches = searches + 1, searched_at = ?2, note = NULL,
                        state = CASE WHEN state = 'ignored' THEN 'wanted' ELSE state END",
                    [issue, now()],
                )
                .map(|_| ())
            })
            .await?;
        self.consider(issue, found).await
    }

    /// See whether the indexers' newest releases have something wanted.
    pub async fn read_feed(&self) -> Result<usize> {
        self.db.write(|c| update_wanted(c)).await?;
        let targets: Vec<Target> = self
            .db
            .read(|c| {
                let ids: Vec<i64> = c
                    .prepare("SELECT issue_id FROM wanted WHERE state = 'wanted'")?
                    .query_map([], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                ids.into_iter()
                    .filter_map(|id| Target::load(c, id).transpose())
                    .collect()
            })
            .await?;
        if targets.is_empty()
            || self
                .indexers
                .list()
                .iter()
                .all(|i| !i.enabled || !i.enable_rss)
        {
            return Ok(0);
        }
        let mut by_name: HashMap<String, Vec<&Target>> = HashMap::new();
        for t in &targets {
            let mut keys: Vec<String> = t.names.iter().map(|n| key(n)).collect();
            keys.sort();
            keys.dedup();
            for k in keys {
                by_name.entry(k).or_default().push(t);
            }
        }
        let (releases, _) = self.indexers.latest(&[], Duration::from_secs(300)).await;
        let mut found: HashMap<i64, Vec<(SearchResult, Score)>> = HashMap::new();
        for r in releases {
            let parsed = parse_name(&r.release.title);
            for t in by_name.get(&key(&parsed.series)).into_iter().flatten() {
                let s = score::score(t, &r.release.title, &parsed, r.release.size);
                if s.rejected.is_none() {
                    found.entry(t.issue).or_default().push((r.clone(), s));
                }
            }
        }
        let mut grabbed = 0;
        for (issue, releases) in found {
            if matches!(self.consider(issue, releases).await?, Found::Grabbed { .. }) {
                grabbed += 1;
            }
        }
        Ok(grabbed)
    }

    /// The wanted issue whose turn it is. Each search that finds nothing
    /// makes the next one wait longer.
    async fn next_search(&self) -> Result<Option<i64>> {
        self.db
            .read(|c| {
                c.query_row(
                    "SELECT issue_id FROM wanted WHERE state = 'wanted'
                       AND NOT EXISTS (SELECT 1 FROM candidates WHERE issue_id = wanted.issue_id AND state = 'waiting')
                       AND searched_at < ?1 - ?2 * CASE WHEN searches < 2 THEN 1 WHEN searches < 4 THEN 3 WHEN searches < 7 THEN 7 ELSE 30 END
                     ORDER BY searched_at, added_at DESC, issue_id LIMIT 1",
                    [now(), DAY],
                    |r| r.get(0),
                )
                .optional()
            })
            .await
    }

    pub async fn run_feed(self) {
        let task = crate::tasks::register(
            "follow",
            "New releases",
            "Looks for issues of followed series among the indexers' newest releases",
            true,
        );
        loop {
            let minutes = self.settings().feed_minutes.clamp(5, 1440);
            task.wait(Duration::from_secs(u64::from(minutes) * 60))
                .await;
            let mut run = task.start();
            match self.read_feed().await {
                Ok(0) => {}
                Ok(n) => task.note(format!("Downloading {n} new issues")),
                Err(e) => run.fail(e),
            }
        }
    }

    pub async fn run_backlog(self) {
        let task = crate::tasks::register(
            "backlog",
            "Missing issues",
            "Searches for newly added issues right away, and again for those not found, spread over the day",
            true,
        );
        loop {
            let daily = self.settings().daily_searches;
            task.set_off(daily == 0);
            let pause = DAY as u64 / u64::from(daily.clamp(1, 1000));
            tokio::select! {
                _ = task.wait(Duration::from_secs(pause)) => {}
                _ = self.added.notified() => {}
            }
            if self.settings().daily_searches == 0
                || self
                    .indexers
                    .list()
                    .iter()
                    .all(|i| !i.enabled || !i.enable_automatic)
            {
                continue;
            }
            let mut run = task.start();
            let result = async {
                self.db.write(|c| update_wanted(c)).await?;
                let n = self.get_fresh().await?;
                if n > 0 {
                    task.note(format!("Downloading {n} issues that were just added"));
                }
                match self.next_search().await? {
                    Some(issue) => {
                        self.set_looking(Some(issue));
                        self.get(issue).await
                    }
                    None => Ok(Found::Nothing),
                }
            }
            .await;
            self.set_looking(None);
            match result {
                Ok(Found::Grabbed { title }) => task.note(format!("Downloading {title}")),
                Ok(_) => {}
                Err(e) => run.fail(e),
            }
        }
    }
}
