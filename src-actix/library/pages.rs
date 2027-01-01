//! Page images and covers, with a cache on disk that is kept to a size.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

use color_eyre::eyre::eyre;
use rusqlite::OptionalExtension;
use tokio::sync::Semaphore;
use tracing::{debug, warn};

use crate::comics::archive::{self, Comic, Kind};
use crate::config::SharedConfig;
use crate::db::Db;
use crate::http_error::{Error, Result};

/// Widths images are resized to; anything asked for is rounded up to one.
const WIDTHS: [u32; 5] = [240, 480, 960, 1440, 2000];
const MAX_COVER_BYTES: usize = 20 * 1024 * 1024;

/// A comic file as the page reader needs it.
#[derive(Debug, Clone)]
pub struct ComicFile {
    pub id: i64,
    pub path: PathBuf,
    pub modified: i64,
    pub pages: i64,
}

#[derive(Clone)]
pub struct Pages {
    db: Db,
    config: SharedConfig,
    dir: PathBuf,
    /// Decoding is heavy; no more than a few at once.
    busy: Arc<Semaphore>,
    http: reqwest::Client,
}

pub struct Image {
    pub data: Vec<u8>,
    pub mime: &'static str,
}

fn image(data: Vec<u8>) -> Image {
    let mime = archive::image_type(&data).unwrap_or("application/octet-stream");
    Image { data, mime }
}

/// Read a cached file and note that it was used, for pruning.
fn cached(path: &Path) -> Option<Vec<u8>> {
    let data = std::fs::read(path).ok()?;
    if let Ok(f) = std::fs::File::options().write(true).open(path) {
        let _ = f.set_modified(SystemTime::now());
    }
    Some(data)
}

/// Write a cached file whole: half-written ones would be served later.
fn store(path: &Path, data: &[u8]) {
    let write = || -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let tmp = path.with_extension(format!("{}.tmp", uuid::Uuid::new_v4().simple()));
        std::fs::write(&tmp, data)?;
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        warn!("Could not cache {}: {e}", path.display());
    }
}

/// Scale an image down to `width`; one that is narrower stays as it is.
fn shrink(data: Vec<u8>, width: u32) -> std::result::Result<Vec<u8>, archive::ComicError> {
    if archive::dimensions(&data).is_some_and(|(w, _)| w <= width) {
        return Ok(data);
    }
    let full = archive::decode(&data)?;
    let small = full.resize(width, u32::MAX, image::imageops::FilterType::Lanczos3);
    archive::encode_jpeg(&small.to_rgb8(), 84)
        .map_err(|e| archive::ComicError::Broken(e.to_string()))
}

impl Pages {
    pub fn new(config: SharedConfig, db: Db, dir: PathBuf) -> Self {
        let cores = std::thread::available_parallelism().map_or(2, |n| n.get());
        Self {
            db,
            config,
            dir,
            busy: Arc::new(Semaphore::new((cores / 2).clamp(2, 6))),
            http: reqwest::Client::builder()
                .user_agent(concat!("Trixtr/", env!("CARGO_PKG_VERSION")))
                .timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
        }
    }

    pub async fn file(&self, id: i64) -> Result<ComicFile> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT id, path, modified, pages FROM files WHERE id = ?1 AND state = 'ok'",
                    [id],
                    comic_file,
                )
                .optional()
            })
            .await?
            .ok_or_else(|| Error::NotFound("That comic isn't there any more".into()))
    }

    /// The file an issue is read from: the one with the most pages.
    pub async fn file_of_issue(&self, issue: i64) -> Result<Option<ComicFile>> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT id, path, modified, pages FROM files WHERE issue_id = ?1 AND state = 'ok'
                     ORDER BY pages DESC, id LIMIT 1",
                    [issue],
                    comic_file,
                )
                .optional()
            })
            .await
    }

    fn page_path(&self, file: &ComicFile, page: usize, width: Option<u32>) -> PathBuf {
        let name = match width {
            Some(w) => format!("{page}-{w}"),
            None => page.to_string(),
        };
        self.dir
            .join("pages")
            .join(format!("{}-{:x}", file.id, file.modified))
            .join(name)
    }

    /// One page, as stored or scaled down to about `width`.
    pub async fn page(&self, file: &ComicFile, page: usize, width: Option<u32>) -> Result<Image> {
        let width = width.and_then(|w| WIDTHS.iter().copied().find(|x| *x >= w));
        let target = self.page_path(file, page, width);
        let whole = self.page_path(file, page, None);
        let hit = {
            let target = target.clone();
            tokio::task::spawn_blocking(move || cached(&target))
                .await
                .ok()
                .flatten()
        };
        if let Some(data) = hit {
            return Ok(image(data));
        }
        let _turn = self.busy.acquire().await.map_err(|e| eyre!("{e}"))?;
        let (this, file) = (self.clone(), file.clone());
        let data = tokio::task::spawn_blocking(move || {
            // Someone else may have made it while this waited
            if let Some(data) = cached(&target) {
                return Ok(data);
            }
            let data = match cached(&whole) {
                Some(data) => data,
                None => this.read_page(&file, page)?,
            };
            match width {
                Some(w) => shrink(data, w).inspect(|d| store(&target, d)),
                None => Ok(data),
            }
        })
        .await
        .map_err(|e| eyre!("{e}"))?
        .map_err(|e| match e {
            archive::ComicError::NoPage(n) => {
                Error::NotFound(format!("There is no page {}", n + 1))
            }
            e => Error::BadRequest(format!("This page can't be shown: {e}")),
        })?;
        Ok(image(data))
    }

    /// Read a page from its comic. What is slow to read again is cached: PDF
    /// pages, and every page of a solid archive at once.
    fn read_page(
        &self,
        file: &ComicFile,
        page: usize,
    ) -> std::result::Result<Vec<u8>, archive::ComicError> {
        let comic = Comic::open(&file.path)?;
        if comic.solid {
            if page >= comic.len() {
                return Err(archive::ComicError::NoPage(page));
            }
            let mut wanted = None;
            comic.all_pages(|n, data| {
                store(&self.page_path(file, n, None), &data);
                if n == page {
                    wanted = Some(data);
                }
                Ok(())
            })?;
            return wanted.ok_or(archive::ComicError::NoPage(page));
        }
        let data = comic.page(page)?;
        if comic.kind == Kind::Pdf {
            store(&self.page_path(file, page, None), &data);
        }
        Ok(data)
    }

    /// An issue's cover: its first page, or the picture the comic database
    /// has when there is no file.
    pub async fn cover(&self, issue: i64, width: u32) -> Result<Image> {
        if let Some(file) = self.file_of_issue(issue).await? {
            return self.page(&file, 0, Some(width)).await;
        }
        let url: Option<String> = self
            .db
            .read(move |c| {
                c.query_row(
                    "SELECT COALESCE(i.cover_url, r.cover_url) FROM issues i JOIN runs r ON r.id = i.run_id WHERE i.id = ?1",
                    [issue],
                    |r| r.get(0),
                )
                .optional()
                .map(Option::flatten)
            })
            .await?;
        let Some(url) = url else {
            return Err(Error::NotFound("No cover yet".into()));
        };
        self.remote(&url, width).await
    }

    /// A picture from a comic database, fetched once and kept.
    pub async fn remote(&self, url: &str, width: u32) -> Result<Image> {
        use sha2::{Digest, Sha256};
        let width = WIDTHS.iter().copied().find(|x| *x >= width).unwrap_or(960);
        let digest = Sha256::digest(url.as_bytes());
        let name: String = digest.iter().take(16).map(|b| format!("{b:02x}")).collect();
        let target = self.dir.join("covers").join(format!("{name}-{width}"));
        {
            let target = target.clone();
            let hit = tokio::task::spawn_blocking(move || cached(&target)).await;
            if let Ok(Some(data)) = hit {
                return Ok(image(data));
            }
        }
        let failed =
            |e: String| Error::UpstreamError(format!("The cover could not be loaded: {e}"));
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| failed(e.to_string()))?;
        if resp
            .content_length()
            .is_some_and(|n| n > MAX_COVER_BYTES as u64)
        {
            return Err(failed("it is too large".into()));
        }
        let data = resp.bytes().await.map_err(|e| failed(e.to_string()))?;
        if data.len() > MAX_COVER_BYTES || archive::image_type(&data).is_none() {
            return Err(failed("it isn't a picture".into()));
        }
        let _turn = self.busy.acquire().await.map_err(|e| eyre!("{e}"))?;
        let data = tokio::task::spawn_blocking(move || {
            shrink(data.to_vec(), width).inspect(|d| store(&target, d))
        })
        .await
        .map_err(|e| eyre!("{e}"))?
        .map_err(|e| failed(e.to_string()))?;
        Ok(image(data))
    }

    /// Delete what was used longest ago until the cache fits its limit.
    pub async fn prune(&self) {
        let limit = self.config.read().map_or(4096, |c| c.library.cache_mb) * 1024 * 1024;
        let dir = self.dir.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let mut files: Vec<(SystemTime, u64, PathBuf)> = walkdir::WalkDir::new(&dir)
                .into_iter()
                .flatten()
                .filter(|e| e.file_type().is_file())
                .filter_map(|e| {
                    let m = e.metadata().ok()?;
                    Some((m.modified().ok()?, m.len(), e.into_path()))
                })
                .collect();
            let mut total: u64 = files.iter().map(|f| f.1).sum();
            if total <= limit {
                return;
            }
            files.sort();
            let before = total;
            for (_, size, path) in files {
                // A little further, so this doesn't run for every new page
                if total <= limit / 10 * 9 {
                    break;
                }
                if std::fs::remove_file(&path).is_ok() {
                    total -= size;
                    if let Some(parent) = path.parent() {
                        // Only goes when empty
                        let _ = std::fs::remove_dir(parent);
                    }
                }
            }
            debug!("Cleared {} MB from the image cache", (before - total) >> 20);
        })
        .await;
    }
}

pub fn comic_file(r: &rusqlite::Row<'_>) -> rusqlite::Result<ComicFile> {
    Ok(ComicFile {
        id: r.get(0)?,
        path: PathBuf::from(r.get::<_, String>(1)?),
        modified: r.get(2)?,
        pages: r.get(3)?,
    })
}
