//! The panels of every page, for reading one at a time.
//!
//! - `model`: finds them with a model, once that is downloaded
//! - `gutters`: finds them by the space between them, until then
//! - `order`: the order they are read in
//! - `captions`: lettering that floats over their edges
//!
//! Pages where the result can't be trusted are shown whole. Corrections made
//! by hand are kept and always win.

pub mod captions;
pub mod gutters;
pub mod model;
pub mod order;

use std::sync::{Arc, Mutex};
use std::time::Duration;

use actix_web::{HttpRequest, HttpResponse, delete, get, post, put, web};
use futures_util::StreamExt;
use rusqlite::{OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use tokio::sync::Semaphore;
use tracing::{info, warn};

use crate::comics::archive;
use crate::db::Db;
use crate::http_error::{Error, Result};
use crate::library::Library;
use crate::library::catalog::{Size, send};
use crate::library::pages::{ComicFile, Image};
use crate::users::{self, Permission};
use model::Model;
use order::{Panel, area, order};

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct PagePanels {
    /// model, gutters or manual
    pub source: String,
    pub width: u32,
    pub height: u32,
    /// When not, the whole page is shown.
    pub confident: bool,
    pub boxes: Vec<Panel>,
    /// The page's captions and balloons.
    #[serde(skip)]
    pub captions: Vec<Panel>,
    /// For each panel, the captions sticking out of it, shown along with it.
    pub outside: Vec<Vec<Panel>>,
}

/// What the model found, or what the gutters show when they are clear and the
/// model isn't sure. That still counts as the model's, as it need not be looked
/// at again.
fn choose(
    model: Option<(Vec<Panel>, bool)>,
    gutters: impl FnOnce() -> (Vec<Panel>, bool),
) -> (&'static str, Vec<Panel>, bool) {
    match model {
        Some((boxes, true)) => ("model", boxes, true),
        Some((boxes, false)) => match gutters() {
            (clear, true) => ("model", clear, true),
            _ => ("model", boxes, false),
        },
        None => {
            let (boxes, sure) = gutters();
            ("gutters", boxes, sure)
        }
    }
}

/// How the model's download is going.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Download {
    pub running: bool,
    pub done: u64,
    pub error: Option<String>,
}

/// Shared as `web::Data<Panels>`.
#[derive(Clone)]
pub struct Panels {
    db: Db,
    library: Library,
    model: Arc<Model>,
    download: Arc<Mutex<Download>>,
    busy: Arc<Semaphore>,
    http: reqwest::Client,
}

impl Panels {
    pub fn new(db: Db, library: Library, models: std::path::PathBuf) -> Self {
        Self {
            db,
            library,
            model: Arc::new(Model::new(models.join("panelglide.onnx"))),
            download: Arc::default(),
            busy: Arc::new(Semaphore::new(2)),
            http: reqwest::Client::builder()
                .user_agent(concat!("Trixtr/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(20))
                .read_timeout(Duration::from_secs(60))
                .build()
                .unwrap_or_default(),
        }
    }

    /// What is known of a page, and whether its captions were looked for.
    async fn stored(&self, file: i64, page: i64) -> Result<Option<(PagePanels, bool)>> {
        // What was guessed by the gutters is found again once there is a model
        let model = self.model.installed();
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT source, width, height, confident, boxes, captions FROM panels
                     WHERE file_id = ?1 AND page = ?2 AND (source <> 'gutters' OR NOT ?3)",
                    params![file, page, model],
                    |r| {
                        let captions: Option<String> = r.get(5)?;
                        let looked = captions.is_some();
                        let list = |s: String| serde_json::from_str(&s).unwrap_or_default();
                        let panels = PagePanels {
                            source: r.get(0)?,
                            width: r.get(1)?,
                            height: r.get(2)?,
                            confident: r.get(3)?,
                            boxes: list(r.get(4)?),
                            captions: captions.map(list).unwrap_or_default(),
                            outside: Vec::new(),
                        };
                        Ok((panels, looked))
                    },
                )
                .optional()
            })
            .await
    }

    async fn store(&self, file: i64, page: i64, p: &PagePanels) -> Result<()> {
        let list = |l: &[Panel]| serde_json::to_string(l).unwrap_or_else(|_| "[]".into());
        let (p, boxes, captions) = (p.clone(), list(&p.boxes), list(&p.captions));
        self.db
            .write(move |c| {
                // The file may have gone while its page was looked at
                c.execute(
                    "INSERT INTO panels (file_id, page, source, width, height, confident, boxes, captions)
                     SELECT id, ?2, ?3, ?4, ?5, ?6, ?7, ?8 FROM files WHERE id = ?1
                     ON CONFLICT (file_id, page) DO UPDATE SET source = excluded.source, width = excluded.width,
                        height = excluded.height, confident = excluded.confident, boxes = excluded.boxes,
                        captions = excluded.captions
                     WHERE source <> 'manual' OR excluded.source = 'manual'",
                    params![file, page, p.source, p.width, p.height, p.confident, boxes, captions],
                )
                .map(|_| ())
            })
            .await
    }

    /// A page's panels, found now when nobody looked for them yet. Not in
    /// reading order, unless someone set them by hand.
    pub async fn of_page(&self, file: &ComicFile, page: usize) -> Result<PagePanels> {
        if let Some((p, true)) = self.stored(file.id, page as i64).await? {
            return Ok(p);
        }
        let image = self.library.pages.page(file, page, None).await?;
        let _turn = self
            .busy
            .acquire()
            .await
            .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
        let known = match self.stored(file.id, page as i64).await? {
            Some((p, true)) => return Ok(p),
            // From before captions were looked for; its panels stay
            other => other.map(|(p, _)| p),
        };
        let model = self.model.clone();
        let found = tokio::task::spawn_blocking(move || {
            let picture = archive::decode(&image.data).ok()?;
            let captions = captions::find(&picture);
            if let Some(p) = known {
                return Some(PagePanels { captions, ..p });
            }
            let by_model = model
                .installed()
                .then(|| model.find(&picture))
                .and_then(|r| r.inspect_err(|e| warn!("{e}")).ok());
            let (source, boxes, confident) = choose(by_model, || gutters::find(&picture));
            Some(PagePanels {
                source: source.into(),
                width: picture.width(),
                height: picture.height(),
                confident,
                boxes,
                captions,
                outside: Vec::new(),
            })
        })
        .await
        .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
        .ok_or_else(|| Error::BadRequest("This page can't be shown".into()))?;
        self.store(file.id, page as i64, &found).await?;
        Ok(found)
    }

    async fn right_to_left(&self, file: i64) -> Result<bool> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT s.right_to_left FROM files f JOIN issues i ON i.id = f.issue_id JOIN runs r ON r.id = i.run_id
                     JOIN series s ON s.id = r.series_id WHERE f.id = ?1",
                    [file],
                    |r| r.get(0),
                )
                .optional()
                .map(|v| v.unwrap_or(false))
            })
            .await
    }

    async fn for_reader(&self, file: &ComicFile, page: usize) -> Result<PagePanels> {
        let mut p = self.of_page(file, page).await?;
        if p.source != "manual" {
            p.boxes = order(&p.boxes, self.right_to_left(file.id).await?);
            p.outside = captions::outside(&p.boxes, &p.captions);
        }
        Ok(p)
    }

    /// A wide panel from the start of an issue, as a banner: only from pages
    /// whose panels are known already.
    async fn banner(&self, issue: i64, width: u32) -> Result<Image> {
        let none = || Error::NotFound("No banner yet".into());
        let file = self
            .library
            .pages
            .file_of_issue(issue)
            .await?
            .ok_or_else(none)?;
        let id = file.id;
        let rows: Vec<(usize, u32, u32, String)> = self
            .db
            .read(move |c| {
                c.prepare(
                    "SELECT page, width, height, boxes FROM panels WHERE file_id = ?1 AND confident = 1 AND page BETWEEN 1 AND 10 ORDER BY page",
                )?
                .query_map([id], |r| Ok((r.get::<_, i64>(0)? as usize, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
            })
            .await?;
        let mut best: Option<(f32, usize, Panel)> = None;
        for (page, w, h, boxes) in rows {
            for p in serde_json::from_str::<Vec<Panel>>(&boxes).unwrap_or_default() {
                let (pw, ph) = (p[2] * w as f32, p[3] * h as f32);
                let aspect = pw / ph.max(1.0);
                if pw < 700.0 || !(1.5..4.0).contains(&aspect) {
                    continue;
                }
                let worth = area(&p) * (2.3 / aspect).min(aspect / 2.3);
                if best.is_none_or(|b| worth > b.0) {
                    best = Some((worth, page, p));
                }
            }
        }
        let (_, page, p) = best.ok_or_else(none)?;
        let whole = self.library.pages.page(&file, page, None).await?;
        let data = tokio::task::spawn_blocking(move || {
            let img = archive::decode(&whole.data).ok()?;
            let (w, h) = (img.width() as f32, img.height() as f32);
            // A little inside, without the frame
            let (pad_x, pad_y) = (p[2] * w * 0.012, p[3] * h * 0.02);
            let crop = img.crop_imm(
                (p[0] * w + pad_x) as u32,
                (p[1] * h + pad_y) as u32,
                (p[2] * w - 2.0 * pad_x).max(1.0) as u32,
                (p[3] * h - 2.0 * pad_y).max(1.0) as u32,
            );
            let crop = if crop.width() > width {
                crop.resize(width, u32::MAX, image::imageops::FilterType::Triangle)
            } else {
                crop
            };
            archive::encode_jpeg(&crop.to_rgb8(), 86).ok()
        })
        .await
        .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
        .ok_or_else(none)?;
        Ok(Image {
            data,
            mime: "image/jpeg",
        })
    }

    fn set_download(&self, change: impl FnOnce(&mut Download)) {
        if let Ok(mut d) = self.download.lock() {
            change(&mut d);
        }
    }

    async fn fetch_model(
        &self,
        url: &str,
        size: u64,
        sha256: &str,
    ) -> std::result::Result<(), String> {
        let target = self.model.path().to_path_buf();
        let part = target.with_extension("part");
        if let Some(dir) = target.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let resp = self
            .http
            .get(url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(|e| e.without_url().to_string())?;
        let mut body = resp.bytes_stream();
        let mut file = tokio::fs::File::create(&part)
            .await
            .map_err(|e| e.to_string())?;
        let (mut hash, mut done) = (Sha256::new(), 0u64);
        while let Some(chunk) = body.next().await {
            let chunk = chunk.map_err(|e| e.without_url().to_string())?;
            done += chunk.len() as u64;
            if done > size {
                break;
            }
            hash.update(&chunk);
            tokio::io::AsyncWriteExt::write_all(&mut file, &chunk)
                .await
                .map_err(|e| e.to_string())?;
            self.set_download(|d| d.done = done);
        }
        file.sync_all().await.map_err(|e| e.to_string())?;
        drop(file);
        let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if done != size || got != sha256 {
            let _ = std::fs::remove_file(&part);
            return Err("what arrived isn't the expected file".into());
        }
        std::fs::rename(&part, &target).map_err(|e| e.to_string())
    }

    /// Find the panels of everything there is, when nothing else is going on.
    pub async fn run_prepare(self) {
        let task = crate::tasks::register(
            "panels",
            "Panels",
            "Finds the panels of new comics ahead of reading them",
            true,
        );
        let mut scanned = self.library.scanned.subscribe();
        loop {
            let on = || self.library.config.read().is_ok_and(|c| c.reader.prepare);
            task.set_off(!on());
            tokio::select! {
                _ = task.wait(Duration::from_secs(900)) => {}
                r = scanned.changed() => if r.is_err() { return },
            }
            if !on() {
                continue;
            }
            let mut run = task.start();
            let mut pages = 0;
            loop {
                match self.prepare_next().await {
                    Ok(true) if on() => pages += 1,
                    Ok(_) => break,
                    Err(e) => {
                        run.fail(e);
                        break;
                    }
                }
                // Leaves room for whoever is reading
                tokio::time::sleep(Duration::from_millis(40)).await;
            }
            if pages > 0 {
                task.note(format!("Looked at {pages} pages"));
            }
        }
    }

    /// Look at one page nobody looked at yet, of the newest comic first.
    async fn prepare_next(&self) -> Result<bool> {
        let model = self.model.installed();
        let next: Option<(ComicFile, i64)> = self
            .db
            .read(move |c| {
                let file = c
                    .query_row(
                        "SELECT f.id, f.path, f.modified, f.pages FROM files f WHERE f.state = 'ok'
                           AND (SELECT COUNT(*) FROM panels WHERE file_id = f.id AND page < f.pages AND captions IS NOT NULL
                                  AND (source <> 'gutters' OR NOT ?1)) < f.pages
                         ORDER BY f.added_at DESC, f.id LIMIT 1",
                        [model],
                        crate::library::pages::comic_file,
                    )
                    .optional()?;
                let Some(file) = file else { return Ok(None) };
                let done: std::collections::HashSet<i64> = c
                    .prepare("SELECT page FROM panels WHERE file_id = ?1 AND captions IS NOT NULL AND (source <> 'gutters' OR NOT ?2)")?
                    .query_map(params![file.id, model], |r| r.get(0))?
                    .collect::<rusqlite::Result<_>>()?;
                let page = (0..file.pages).find(|p| !done.contains(p));
                Ok(page.map(|p| (file, p)))
            })
            .await?;
        let Some((file, page)) = next else {
            return Ok(false);
        };
        if let Err(e) = self.of_page(&file, page as usize).await {
            // Don't come back to a page that can't be read
            warn!("Page {} of {}: {e}", page + 1, file.path.display());
            let blank = PagePanels {
                source: "manual".into(),
                width: 0,
                height: 0,
                confident: false,
                boxes: Vec::new(),
                captions: Vec::new(),
                outside: Vec::new(),
            };
            self.store(file.id, page, &blank).await?;
        }
        Ok(true)
    }
}

#[get("/files/{id}/panels/{page}")]
async fn get_panels(
    req: HttpRequest,
    panels: web::Data<Panels>,
    path: web::Path<(i64, usize)>,
) -> Result<HttpResponse> {
    users::current(&req)?;
    let (id, page) = path.into_inner();
    let file = panels.library.pages.file(id).await?;
    Ok(HttpResponse::Ok().json(panels.for_reader(&file, page).await?))
}

#[derive(Deserialize)]
struct Edited {
    /// In reading order. None at all shows the whole page.
    boxes: Vec<Panel>,
}

#[put("/files/{id}/panels/{page}")]
async fn put_panels(
    req: HttpRequest,
    panels: web::Data<Panels>,
    path: web::Path<(i64, usize)>,
    body: web::Json<Edited>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (id, page) = path.into_inner();
    let boxes = body.into_inner().boxes;
    let fits = |p: &Panel| {
        p.iter().all(|v| (0.0..=1.0).contains(v))
            && p[2] >= 0.01
            && p[3] >= 0.01
            && p[0] + p[2] <= 1.001
            && p[1] + p[3] <= 1.001
    };
    if boxes.len() > 60 || !boxes.iter().all(fits) {
        return Err(Error::BadRequest("Panels have to lie on the page".into()));
    }
    let file = panels.library.pages.file(id).await?;
    let now = panels.of_page(&file, page).await?;
    let edited = PagePanels {
        source: "manual".into(),
        confident: !boxes.is_empty(),
        boxes,
        captions: Vec::new(),
        outside: Vec::new(),
        ..now
    };
    panels.store(id, page as i64, &edited).await?;
    Ok(HttpResponse::Ok().json(edited))
}

/// Forget corrections and find the page's panels again.
#[delete("/files/{id}/panels/{page}")]
async fn reset_panels(
    req: HttpRequest,
    panels: web::Data<Panels>,
    path: web::Path<(i64, usize)>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (id, page) = path.into_inner();
    let file = panels.library.pages.file(id).await?;
    panels
        .db
        .write(move |c| {
            c.execute(
                "DELETE FROM panels WHERE file_id = ?1 AND page = ?2",
                [id, page as i64],
            )
            .map(|_| ())
        })
        .await?;
    Ok(HttpResponse::Ok().json(panels.for_reader(&file, page).await?))
}

#[get("/issues/{id}/banner")]
async fn get_banner(
    req: HttpRequest,
    panels: web::Data<Panels>,
    id: web::Path<i64>,
    size: web::Query<Size>,
) -> Result<HttpResponse> {
    users::current(&req)?;
    let mut resp = send(
        panels
            .banner(id.into_inner(), size.w.unwrap_or(1600).clamp(320, 2000))
            .await?,
    );
    // A better one may be found later
    resp.headers_mut().insert(
        actix_web::http::header::CACHE_CONTROL,
        actix_web::http::header::HeaderValue::from_static("private, max-age=86400"),
    );
    Ok(resp)
}

#[get("/panels/status")]
async fn status(req: HttpRequest, panels: web::Data<Panels>) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (pages, found, sure): (i64, i64, i64) = panels
        .db
        .read(|c| {
            c.query_row(
                "SELECT (SELECT COALESCE(SUM(pages), 0) FROM files WHERE state = 'ok'), COUNT(*), COALESCE(SUM(confident), 0) FROM panels",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
        })
        .await?;
    let download = panels
        .download
        .lock()
        .map(|d| d.clone())
        .unwrap_or_default();
    Ok(HttpResponse::Ok().json(json!({
        "installed": panels.model.installed(), "size": model::SIZE, "url": model::URL, "download": download,
        "pages": pages, "found": found, "confident": sure,
    })))
}

/// Download the model. Only ever started by someone.
#[post("/panels/model")]
async fn install(req: HttpRequest, panels: web::Data<Panels>) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    {
        let mut d = panels
            .download
            .lock()
            .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
        if d.running || panels.model.installed() {
            return Ok(HttpResponse::Ok().json(json!({ "success": true })));
        }
        *d = Download {
            running: true,
            ..Default::default()
        };
    }
    let panels = panels.get_ref().clone();
    actix_web::rt::spawn(async move {
        let result = panels
            .fetch_model(model::URL, model::SIZE, model::SHA256)
            .await;
        match &result {
            Ok(()) => info!("The panel model is in place"),
            Err(e) => warn!("Downloading the panel model failed: {e}"),
        }
        panels.set_download(|d| {
            d.running = false;
            d.error = result.err();
        });
        panels.library.scanned.send_modify(|n| *n += 1);
    });
    Ok(HttpResponse::Accepted().json(json!({ "success": true })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(get_panels)
        .service(put_panels)
        .service(reset_panels)
        .service(get_banner)
        .service(status)
        .service(install);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::encode_jpeg;
    use crate::comics::archive::tests::Temp;
    use crate::library::tests::library;
    use std::io::Write;

    #[test]
    fn clear_gutters_help_out_when_the_model_is_unsure() {
        let (a, b) = (vec![[0.0, 0.0, 1.0, 0.5]], vec![[0.0, 0.5, 1.0, 0.5]]);
        let gutters = |sure| {
            let b = b.clone();
            move || (b, sure)
        };
        let sure = choose(Some((a.clone(), true)), gutters(true));
        assert_eq!(sure, ("model", a.clone(), true));
        let helped = choose(Some((a.clone(), false)), gutters(true));
        assert_eq!(helped, ("model", b.clone(), true));
        let neither = choose(Some((a.clone(), false)), gutters(false));
        assert_eq!(neither, ("model", a, false));
        assert_eq!(choose(None, gutters(false)), ("gutters", b.clone(), false));
    }

    #[actix_web::test]
    async fn panels_are_found_kept_and_corrected() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        let layout = [
            [0.04, 0.04, 0.92, 0.3],
            [0.04, 0.38, 0.44, 0.58],
            [0.52, 0.38, 0.44, 0.58],
        ];
        let page = gutters::tests::draw(1000, 1500, 255, &layout);
        let jpeg = encode_jpeg(&page.to_rgb8(), 90).unwrap();
        let mut zip =
            zip::ZipWriter::new(std::fs::File::create(t.0.join("comics/Saga 1.cbz")).unwrap());
        for n in 0..3 {
            zip.start_file(format!("{n}.jpg"), zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(&jpeg).unwrap();
        }
        zip.finish().unwrap();
        lib.scan(id).await.unwrap();
        let panels = Panels::new(lib.db.clone(), lib.clone(), t.0.join("models"));
        let file = lib.pages.file(1).await.unwrap();
        let p = panels.for_reader(&file, 1).await.unwrap();
        assert!(p.confident && p.boxes.len() == 3, "{p:?}");
        assert!(p.boxes[1][0] < p.boxes[2][0]);
        // Manga is read the other way, without looking for panels again
        lib.db
            .write(|c| {
                c.execute("UPDATE series SET right_to_left = 1", [])
                    .map(|_| ())
            })
            .await
            .unwrap();
        let p = panels.for_reader(&file, 1).await.unwrap();
        assert!(p.boxes[1][0] > p.boxes[2][0]);
        // Found by an earlier version: the panels stay, captions are added
        let kept = PagePanels {
            boxes: vec![layout[0]],
            captions: vec![[0.1, 0.32, 0.3, 0.05]],
            ..p.clone()
        };
        panels.store(1, 0, &kept).await.unwrap();
        let shown = panels.for_reader(&file, 0).await.unwrap();
        assert_eq!(shown.outside, std::slice::from_ref(&kept.captions));
        lib.db
            .write(|c| {
                c.execute("UPDATE panels SET captions = NULL WHERE page = 0", [])
                    .map(|_| ())
            })
            .await
            .unwrap();
        let again = panels.for_reader(&file, 0).await.unwrap();
        assert_eq!((again.boxes, again.captions.len()), (kept.boxes, 0));

        let manual = PagePanels {
            source: "manual".into(),
            boxes: vec![layout[1]],
            ..p
        };
        panels.store(1, 1, &manual).await.unwrap();
        let mut others = 0;
        while panels.prepare_next().await.unwrap() {
            others += 1;
            assert!(others < 10);
        }
        assert_eq!(others, 1);
        assert_eq!(
            panels.for_reader(&file, 1).await.unwrap().boxes,
            [layout[1]]
        );
        // The widest panel makes the banner
        let banner = panels.banner(1, 1600).await.unwrap();
        let (w, h) = archive::dimensions(&banner.data).unwrap();
        assert!(w as f32 / h as f32 > 1.8, "{w}x{h}");
    }

    #[actix_web::test]
    async fn a_model_that_isnt_the_right_one_is_thrown_away() {
        let t = Temp::new();
        let (lib, _) = library(&t).await;
        let server = wiremock::MockServer::start().await;
        wiremock::Mock::given(wiremock::matchers::any())
            .respond_with(wiremock::ResponseTemplate::new(200).set_body_string("abc"))
            .mount(&server)
            .await;
        let panels = Panels::new(lib.db.clone(), lib.clone(), t.0.join("models"));
        assert!(panels.fetch_model(&server.uri(), 3, "00").await.is_err());
        assert_eq!(std::fs::read_dir(t.0.join("models")).unwrap().count(), 0);
        let right = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        panels.fetch_model(&server.uri(), 3, right).await.unwrap();
        assert!(t.0.join("models/panelglide.onnx").exists());
    }
}
