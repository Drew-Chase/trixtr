//! Scanning library folders: finds new, changed, moved and missing comics.
//!
//! Only files whose size or time changed are opened. A file that turns up
//! elsewhere is recognised by its hash, so its issue and everyone's progress
//! stay with it. Nothing on disk is ever changed by a scan.

use std::collections::HashMap;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

use rusqlite::{Connection, OptionalExtension, params};
use serde::Serialize;
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use super::Library;
use super::store::{self, now};
use crate::comics::archive::{Comic, ComicError};
use crate::comics::filename::{Parsed, parse_path};
use crate::comics::info::ComicInfo;
use crate::http_error::{Error, Result};

const EXTENSIONS: &[&str] = &["cbz", "cbr", "pdf", "cb7", "cbt"];

/// How a scan is going, for the UI.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Progress {
    pub running: bool,
    pub library: Option<String>,
    pub done: usize,
    pub total: usize,
    /// The last scan's result, or why it stopped.
    pub message: Option<String>,
    pub failed: bool,
}

/// What opening one file told.
pub struct Examined {
    pub path: PathBuf,
    pub size: u64,
    pub modified: i64,
    pub hash: Option<String>,
    pub format: String,
    pub pages: usize,
    pub state: &'static str,
    pub error: Option<String>,
    pub parsed: Parsed,
    pub info: Option<ComicInfo>,
}

/// SHA-256 over the size and both ends of a file. Quick, and enough to tell
/// that a file was moved.
pub fn fingerprint(path: &Path) -> std::io::Result<String> {
    const PART: u64 = 128 * 1024;
    let mut f = std::fs::File::open(path)?;
    let size = f.metadata()?.len();
    let mut hash = Sha256::new();
    hash.update(size.to_le_bytes());
    let mut buf = Vec::new();
    (&mut f).take(PART).read_to_end(&mut buf)?;
    if size > PART {
        f.seek(SeekFrom::Start(PART.max(size.saturating_sub(PART))))?;
        f.take(PART).read_to_end(&mut buf)?;
    }
    hash.update(&buf);
    Ok(hash.finalize().iter().map(|b| format!("{b:02x}")).collect())
}

pub fn modified_secs(m: &std::fs::Metadata) -> i64 {
    m.modified()
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map_or(0, |d| d.as_secs() as i64)
}

/// Open a comic and read what it says about itself.
pub fn examine(path: &Path, root: &Path) -> std::io::Result<Examined> {
    let meta = path.metadata()?;
    let mut parsed = parse_path(path, root);
    let extension = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    let mut out = Examined {
        path: path.to_path_buf(),
        size: meta.len(),
        modified: modified_secs(&meta),
        hash: fingerprint(path).ok(),
        format: extension,
        pages: 0,
        state: "ok",
        error: None,
        parsed: Parsed::default(),
        info: None,
    };
    match Comic::open(path) {
        Ok(comic) => {
            out.format = comic.kind.extension().into();
            out.pages = comic.len();
            out.info = comic.info().as_deref().and_then(ComicInfo::parse);
            // A first page that can't be read means the rest won't either
            if let Err(e) = comic.page(0) {
                out.state = "broken";
                out.error = Some(e.to_string());
            }
        }
        Err(ComicError::Io(e)) => return Err(e),
        Err(ComicError::Unsupported) => {
            out.state = "unsupported";
            out.error = Some(match out.format.as_str() {
                "cb7" | "cbt" => format!("{} files can't be read yet", out.format.to_uppercase()),
                _ => "It isn't a ZIP, RAR or PDF inside".into(),
            });
        }
        Err(e) => {
            out.state = "broken";
            out.error = Some(e.to_string());
        }
    }
    if let Some(info) = &out.info {
        info.improve(&mut parsed);
    }
    out.parsed = parsed;
    Ok(out)
}

/// What a scan did with one file.
#[derive(Debug, PartialEq, Eq)]
pub enum Outcome {
    Added,
    Changed,
    Moved,
}

/// Record an examined file and the issue it is.
pub fn record(c: &Connection, library: i64, e: &Examined) -> rusqlite::Result<(i64, Outcome)> {
    let path = e.path.to_string_lossy().into_owned();
    let parsed = serde_json::to_string(&(&e.parsed, &e.info)).unwrap_or_else(|_| "{}".into());
    let known: Option<(i64, bool)> = c
        .query_row(
            "SELECT id, locked FROM files WHERE path = ?1",
            [&path],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    // The same file under another name, whose old one is gone
    let moved = if known.is_none() {
        let same: Vec<(i64, String, bool)> = c
            .prepare("SELECT id, path, locked FROM files WHERE hash = ?1 AND size = ?2")?
            .query_map(params![e.hash, e.size as i64], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        same.into_iter()
            .find(|(_, old, _)| !Path::new(old).exists())
    } else {
        None
    };
    if let Some((id, _, _)) = moved {
        c.execute(
            "UPDATE files SET path = ?2, library_id = ?3, modified = ?4, state = ?5, error = ?6, pages = ?7, format = ?8, parsed = ?9 WHERE id = ?1",
            params![id, path, library, e.modified, e.state, e.error, e.pages as i64, e.format, parsed],
        )?;
        return Ok((id, Outcome::Moved));
    }
    // Broken comics are filed too, so they show where they belong
    let issue = match known {
        Some((_, true)) => None,
        _ if e.state == "unsupported" => None,
        _ => Some(store::place(c, &e.parsed, e.info.as_ref())?),
    };
    if let Some((id, locked)) = known {
        // Panels were found on the old pages
        c.execute(
            "DELETE FROM panels WHERE file_id = ?1 AND source <> 'manual'",
            [id],
        )?;
        c.execute(
            "UPDATE files SET size = ?2, modified = ?3, hash = ?4, format = ?5, pages = ?6, state = ?7, error = ?8,
                parsed = ?9, issue_id = CASE WHEN ?10 THEN issue_id ELSE ?11 END WHERE id = ?1",
            params![id, e.size as i64, e.modified, e.hash, e.format, e.pages as i64, e.state, e.error, parsed, locked, issue],
        )?;
        return Ok((id, Outcome::Changed));
    }
    let id = c.query_row(
        "INSERT INTO files (library_id, issue_id, path, size, modified, hash, format, pages, state, error, parsed, added_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11,
            -- A folder's first scan finds comics that were there all along, so their own dates count
            CASE WHEN (SELECT scanned_at FROM libraries WHERE id = ?1) IS NULL THEN MIN(?5, ?12) ELSE ?12 END) RETURNING id",
        params![library, issue, path, e.size as i64, e.modified, e.hash, e.format, e.pages as i64, e.state, e.error, parsed, now()],
        |r| r.get(0),
    )?;
    Ok((id, Outcome::Added))
}

fn find_comics(root: &Path) -> std::io::Result<Vec<(PathBuf, u64, i64)>> {
    // Fails here when the folder can't be read at all
    std::fs::read_dir(root)?;
    let hidden = |name: &std::ffi::OsStr| name.to_string_lossy().starts_with('.');
    let mut out = Vec::new();
    for entry in walkdir::WalkDir::new(root)
        .into_iter()
        .filter_entry(|e| e.depth() == 0 || !hidden(e.file_name()))
    {
        let entry = match entry {
            Ok(e) => e,
            // A part that can't be read must not look like missing comics
            Err(e) => return Err(std::io::Error::other(e.to_string())),
        };
        let wanted = entry
            .path()
            .extension()
            .is_some_and(|e| EXTENSIONS.iter().any(|x| e.eq_ignore_ascii_case(x)));
        if entry.file_type().is_file()
            && wanted
            && let Ok(m) = entry.metadata()
        {
            out.push((entry.into_path(), m.len(), modified_secs(&m)));
        }
    }
    Ok(out)
}

impl Library {
    /// Look through one library's folder.
    pub async fn scan(&self, id: i64) -> Result<()> {
        let _turn = self.scanning.lock().await;
        let Some((name, root)) = self
            .db
            .read(move |c| {
                c.query_row(
                    "SELECT name, path FROM libraries WHERE id = ?1",
                    [id],
                    |r| {
                        Ok((
                            r.get::<_, String>(0)?,
                            PathBuf::from(r.get::<_, String>(1)?),
                        ))
                    },
                )
                .optional()
            })
            .await?
        else {
            return Err(Error::NotFound("No such library".into()));
        };
        self.progress(|p| {
            *p = Progress {
                running: true,
                library: Some(name.clone()),
                ..Default::default()
            }
        });
        let result = self.scan_folder(id, &root).await;
        self.progress(|p| {
            p.running = false;
            p.failed = result.is_err();
            p.message = Some(match &result {
                Ok(summary) => summary.clone(),
                Err(e) => e.to_string(),
            });
        });
        match &result {
            Ok(summary) => info!("Scanned {name}: {summary}"),
            Err(e) => warn!("Scanning {name} failed: {e}"),
        }
        self.scanned.send_modify(|n| *n += 1);
        result.map(|_| ())
    }

    async fn scan_folder(&self, id: i64, root: &Path) -> Result<String> {
        let folder = root.to_path_buf();
        let found = tokio::task::spawn_blocking(move || find_comics(&folder))
            .await
            .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
            .map_err(|e| {
                Error::BadRequest(format!("The folder {} can't be read: {e}", root.display()))
            })?;
        let known: HashMap<String, (i64, i64, String)> = self
            .db
            .read(move |c| {
                c.prepare("SELECT path, size, modified, state FROM files WHERE library_id = ?1")?
                    .query_map([id], |r| Ok((r.get(0)?, (r.get(1)?, r.get(2)?, r.get(3)?))))?
                    .collect()
            })
            .await?;
        // An empty folder is more likely a drive that isn't there than a
        // collection that was deleted
        let had = known
            .values()
            .filter(|(_, _, state)| state != "missing")
            .count();
        if found.is_empty() && had > 0 {
            return Err(Error::BadRequest(format!(
                "{} is empty, but {had} comics were there. Is the drive connected? Nothing was changed",
                root.display()
            )));
        }
        let todo: Vec<PathBuf> = found
            .iter()
            .filter(|(path, size, modified)| {
                known
                    .get(path.to_string_lossy().as_ref())
                    .is_none_or(|(s, m, state)| {
                        *s != *size as i64 || m != modified || state == "missing"
                    })
            })
            .map(|f| f.0.clone())
            .collect();
        self.progress(|p| p.total = todo.len());

        let (mut added, mut changed, mut moved, mut broken) = (0, 0, 0, 0);
        let done = AtomicUsize::new(0);
        use futures_util::StreamExt;
        let mut results = futures_util::stream::iter(todo)
            .map(|path| {
                let root = root.to_path_buf();
                tokio::task::spawn_blocking(move || (examine(&path, &root), path))
            })
            .buffered(4);
        let mut batch: Vec<Examined> = Vec::new();
        loop {
            let next = results.next().await;
            let last = next.is_none();
            match next {
                Some(Ok((Ok(e), _))) => batch.push(e),
                Some(Ok((Err(e), path))) => warn!("{} can't be read: {e}", path.display()),
                Some(Err(e)) => warn!("A comic could not be looked at: {e}"),
                None => {}
            }
            if !last {
                let n = done.fetch_add(1, Ordering::Relaxed) + 1;
                self.progress(|p| p.done = n);
            }
            if batch.len() < 25 && !last {
                continue;
            }
            let files = std::mem::take(&mut batch);
            broken += files.iter().filter(|f| f.state != "ok").count();
            let outcomes = self
                .db
                .write(move |c| {
                    let tx = c.transaction()?;
                    let out: rusqlite::Result<Vec<Outcome>> = files
                        .iter()
                        .map(|e| record(&tx, id, e).map(|r| r.1))
                        .collect();
                    let out = out?;
                    tx.commit()?;
                    Ok(out)
                })
                .await?;
            for outcome in outcomes {
                match outcome {
                    Outcome::Added => added += 1,
                    Outcome::Changed => changed += 1,
                    Outcome::Moved => moved += 1,
                }
            }
            if last {
                break;
            }
        }

        let seen: std::collections::HashSet<String> = found
            .iter()
            .map(|f| f.0.to_string_lossy().into_owned())
            .collect();
        let missing = self
            .db
            .write(move |c| {
                let tx = c.transaction()?;
                let gone: Vec<(i64, String)> = tx
                    .prepare(
                        "SELECT id, path FROM files WHERE library_id = ?1 AND state <> 'missing'",
                    )?
                    .query_map([id], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect::<rusqlite::Result<_>>()?;
                let mut n = 0;
                for (file, path) in gone {
                    if !seen.contains(&path) {
                        n +=
                            tx.execute("UPDATE files SET state = 'missing' WHERE id = ?1", [file])?;
                    }
                }
                store::prune(&tx)?;
                tx.execute(
                    "UPDATE libraries SET scanned_at = ?2 WHERE id = ?1",
                    [id, now()],
                )?;
                tx.commit()?;
                Ok(n)
            })
            .await?;
        let mut parts = vec![format!("{} comics", found.len())];
        for (n, what) in [
            (added, "new"),
            (changed, "changed"),
            (moved, "moved"),
            (missing, "missing"),
            (broken, "can't be read"),
        ] {
            if n > 0 {
                parts.push(format!("{n} {what}"));
            }
        }
        Ok(parts.join(", "))
    }
}
