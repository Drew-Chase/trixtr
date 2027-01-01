//! The library: folders of comics, what is in them, and how they are kept.
//!
//! - `store`: finds or makes the series, run and issue of a file
//! - `scan`: looks through the folders
//! - `pages`: page images and covers, cached
//! - `catalog`: browsing, search and reading progress (`/api`)
//! - `manage`: library folders, scans and files with problems (`/api`)

pub mod catalog;
pub mod manage;
pub mod organize;
pub mod pages;
pub mod scan;
pub mod store;

use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use tokio::sync::watch;
use tracing::warn;

use crate::config::SharedConfig;
use crate::db::Db;
use crate::http_error::Result;
use pages::Pages;

/// Shared as `web::Data<Library>`.
#[derive(Clone)]
pub struct Library {
    pub(crate) db: Db,
    pub(crate) config: SharedConfig,
    pub pages: Pages,
    state: Arc<Mutex<scan::Progress>>,
    /// One scan, import or move of files at a time.
    pub(crate) scanning: Arc<tokio::sync::Mutex<()>>,
    /// Tells whoever works on new comics that a scan ended.
    pub(crate) scanned: Arc<watch::Sender<u64>>,
}

impl Library {
    pub fn new(config: SharedConfig, db: Db, cache: PathBuf) -> Self {
        Self {
            pages: Pages::new(config.clone(), db.clone(), cache),
            db,
            config,
            state: Arc::default(),
            scanning: Arc::default(),
            scanned: Arc::new(watch::Sender::new(0)),
        }
    }

    fn progress(&self, change: impl FnOnce(&mut scan::Progress)) {
        if let Ok(mut p) = self.state.lock() {
            change(&mut p);
        }
    }

    pub fn scan_progress(&self) -> scan::Progress {
        self.state.lock().map(|p| p.clone()).unwrap_or_default()
    }

    pub async fn scan_all(&self) -> Result<()> {
        let ids: Vec<i64> = self
            .db
            .read(|c| {
                c.prepare("SELECT id FROM libraries ORDER BY id")?
                    .query_map([], |r| r.get(0))?
                    .collect()
            })
            .await?;
        let mut failed = None;
        for id in ids {
            // One folder's trouble doesn't keep the others from being scanned
            if let Err(e) = self.scan(id).await {
                failed = Some(e);
            }
        }
        failed.map_or(Ok(()), Err)
    }

    /// Scan every few hours, as the settings say.
    pub async fn run_scans(self) {
        let task = crate::tasks::register(
            "scan",
            "Library scan",
            "Looks for new, changed and missing comics in every library folder",
            true,
        );
        loop {
            let hours = self.config.read().map_or(12, |c| c.library.scan_hours);
            task.set_off(false);
            let early = if hours == 0 {
                task.set_next(None);
                task.woken().await;
                true
            } else {
                task.wait(Duration::from_secs(u64::from(hours) * 3600))
                    .await
            };
            let _ = early;
            let mut run = task.start();
            if let Err(e) = self.scan_all().await {
                run.fail(e);
            }
        }
    }

    /// Keep the image cache to its size.
    pub async fn run_cache_cleanup(self) {
        let task = crate::tasks::register(
            "image-cache",
            "Image cache",
            "Clears page images that weren't used for the longest time",
            true,
        );
        loop {
            task.wait(Duration::from_secs(1800)).await;
            let _run = task.start();
            self.pages.prune().await;
            if let Err(e) = self.forget_old_answers().await {
                warn!("Clearing old answers failed: {e}");
            }
        }
    }

    /// Database answers older than three months are asked for again.
    async fn forget_old_answers(&self) -> Result<()> {
        self.db
            .write(|c| {
                c.execute(
                    "DELETE FROM metadata_cache WHERE fetched_at < ?1",
                    [store::now() - 90 * 86_400],
                )
                .map(|_| ())
            })
            .await
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::comics::archive::tests::{Temp, write_cbz, write_pdf};
    use crate::config::models::AppConfig;
    use std::sync::RwLock;

    pub async fn library(temp: &Temp) -> (Library, i64) {
        let db = Db::open_temporary().unwrap();
        let config = Arc::new(RwLock::new(AppConfig::default()));
        let root = temp.0.join("comics");
        std::fs::create_dir_all(&root).unwrap();
        let path = root.to_string_lossy().into_owned();
        let id = db
            .write(move |c| {
                c.query_row(
                    "INSERT INTO libraries (name, path, created_at) VALUES ('Comics', ?1, 0) RETURNING id",
                    [path],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        (Library::new(config, db, temp.0.join("cache")), id)
    }

    async fn rows(lib: &Library) -> Vec<(String, String, String)> {
        lib.db
            .read(|c| {
                c.prepare(
                    "SELECT f.path, f.state, COALESCE(s.name || ' ' || i.number, '-') FROM files f
                     LEFT JOIN issues i ON i.id = f.issue_id LEFT JOIN runs r ON r.id = i.run_id
                     LEFT JOIN series s ON s.id = r.series_id ORDER BY f.path",
                )?
                .query_map([], |r| {
                    let path: String = r.get(0)?;
                    let name = path
                        .rsplit(['/', '\\'])
                        .next()
                        .unwrap_or_default()
                        .to_string();
                    Ok((name, r.get(1)?, r.get(2)?))
                })?
                .collect()
            })
            .await
            .unwrap()
    }

    #[actix_web::test]
    async fn a_scan_finds_files_and_follows_them_when_they_move() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        let root = t.0.join("comics");
        std::fs::create_dir_all(root.join("Saga (2012)")).unwrap();
        let info =
            "<ComicInfo><Series>Batman</Series><Number>7</Number><Volume>2016</Volume></ComicInfo>";
        write_cbz(&root.join("Saga (2012)/Saga 001 (2012).cbz"), 3, None);
        write_cbz(&root.join("mislabeled 99.cbr"), 4, Some(info));
        write_pdf(&root.join("Hawkeye 2.pdf"), 2);
        std::fs::write(root.join("Broken 1.cbz"), b"PK\x03\x04nope").unwrap();
        std::fs::write(root.join("Old 1.cb7"), b"7z\xbc\xaf\x27\x1c........").unwrap();
        lib.scan(id).await.unwrap();
        let row = |a: &str, b: &str, c: &str| (a.to_string(), b.to_string(), c.to_string());
        let all = rows(&lib).await;
        assert!(
            all.contains(&row("Saga 001 (2012).cbz", "ok", "Saga 1")),
            "{all:?}"
        );
        assert!(
            all.contains(&row("mislabeled 99.cbr", "ok", "Batman 7")),
            "{all:?}"
        );
        assert!(
            all.contains(&row("Hawkeye 2.pdf", "ok", "Hawkeye 2")),
            "{all:?}"
        );
        assert!(
            all.contains(&row("Broken 1.cbz", "broken", "Broken 1")),
            "{all:?}"
        );
        assert!(
            all.contains(&row("Old 1.cb7", "unsupported", "-")),
            "{all:?}"
        );

        // Nothing to do the second time
        lib.scan(id).await.unwrap();
        assert_eq!(lib.scan_progress().total, 0);

        // Moved and renamed: the same row, with its issue
        let before: i64 = lib
            .db
            .read(|c| {
                c.query_row(
                    "SELECT id FROM files WHERE path LIKE '%Saga 001%'",
                    [],
                    |r| r.get(0),
                )
            })
            .await
            .unwrap();
        std::fs::rename(
            root.join("Saga (2012)/Saga 001 (2012).cbz"),
            root.join("x.cbz"),
        )
        .unwrap();
        std::fs::remove_file(root.join("Hawkeye 2.pdf")).unwrap();
        lib.scan(id).await.unwrap();
        let after: i64 = lib
            .db
            .read(|c| {
                c.query_row("SELECT id FROM files WHERE path LIKE '%x.cbz'", [], |r| {
                    r.get(0)
                })
            })
            .await
            .unwrap();
        assert_eq!(before, after);
        let all = rows(&lib).await;
        assert!(all.contains(&row("x.cbz", "ok", "Saga 1")), "{all:?}");
        assert!(
            all.contains(&row("Hawkeye 2.pdf", "missing", "Hawkeye 2")),
            "{all:?}"
        );
    }

    #[actix_web::test]
    async fn only_comics_added_after_the_first_scan_are_new() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        let root = t.0.join("comics");
        let long_ago = std::time::SystemTime::now() - std::time::Duration::from_secs(90 * 86400);
        let add = |name: &str| {
            write_cbz(&root.join(name), 3, None);
            let file = std::fs::File::options()
                .write(true)
                .open(root.join(name))
                .unwrap();
            file.set_modified(long_ago).unwrap();
        };
        add("saga 1.cbz");
        lib.scan(id).await.unwrap();
        add("saga 2.cbz");
        lib.scan(id).await.unwrap();
        let recent: Vec<bool> = lib
            .db
            .read(|c| {
                c.prepare("SELECT added_at > strftime('%s') - 86400 FROM files ORDER BY path")?
                    .query_map([], |r| r.get(0))?
                    .collect()
            })
            .await
            .unwrap();
        assert_eq!(recent, [false, true]);
        assert_eq!(rows(&lib).await[0].2, "Saga 1", "named with a capital");
    }

    #[actix_web::test]
    async fn an_unplugged_drive_loses_nothing() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        let root = t.0.join("comics");
        write_cbz(&root.join("Saga 1.cbz"), 3, None);
        lib.scan(id).await.unwrap();
        let away = t.0.join("away");
        std::fs::rename(&root, &away).unwrap();
        assert!(lib.scan(id).await.is_err(), "no folder");
        std::fs::create_dir(&root).unwrap();
        assert!(lib.scan(id).await.is_err(), "an empty mount point");
        assert_eq!(rows(&lib).await[0].1, "ok");
    }

    #[actix_web::test]
    async fn pages_are_scaled_and_cached() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        write_cbz(&t.0.join("comics/Saga 1.cbz"), 3, None);
        lib.scan(id).await.unwrap();
        let file = lib.pages.file(1).await.unwrap();
        let whole = lib.pages.page(&file, 1, None).await.unwrap();
        assert_eq!(whole.data, crate::comics::archive::tests::page(1));
        assert!(lib.pages.page(&file, 3, None).await.is_err());
        let cover = lib.pages.cover(1, 100).await.unwrap();
        assert_eq!(cover.mime, "image/jpeg");
        assert!(t.0.join("cache/pages").exists());
        lib.config.write().unwrap().library.cache_mb = 0;
        lib.pages.prune().await;
        let left = walkdir::WalkDir::new(t.0.join("cache"))
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .count();
        assert_eq!(left, 0);
    }
}
