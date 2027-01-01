//! Finished downloads into the library. Each comic is opened first, filed
//! under its proper name, and only then does it leave the download folder.
//! What isn't surely known waits for someone to say what it is.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use rusqlite::{OptionalExtension, params};
use tracing::{info, warn};

use super::Acquire;
use super::score::Target;
use crate::comics::archive::{self, Comic};
use crate::comics::filename::{Kind, Parsed, key, parse_name, tidy_number};
use crate::comics::info::ComicInfo;
use crate::http_error::{Error, Result};
use crate::library::organize::{Move, Naming, place_for};
use crate::library::scan;
use crate::library::store::{self, now};

/// A download whose files wait to be filed.
#[derive(Debug, Clone)]
struct Arrival {
    job: String,
    issue: Option<i64>,
    title: String,
    storage: PathBuf,
}

struct FoundComic {
    path: PathBuf,
    ext: &'static str,
    info: Option<ComicInfo>,
}

/// Every comic in a folder that can be opened, and how many couldn't.
fn comics_in(dir: &Path) -> (Vec<FoundComic>, usize) {
    let (mut out, mut bad) = (Vec::new(), 0);
    for entry in walkdir::WalkDir::new(dir)
        .sort_by_file_name()
        .into_iter()
        .flatten()
    {
        if !entry.file_type().is_file()
            || matches!(
                archive::sniff(entry.path()),
                Err(_) | Ok(archive::Kind::Other)
            )
        {
            continue;
        }
        match Comic::open(entry.path()).and_then(|c| c.page(0).map(|_| c)) {
            Ok(c) => out.push(FoundComic {
                path: entry.path().to_path_buf(),
                ext: c.kind.extension(),
                info: c.info().as_deref().and_then(ComicInfo::parse),
            }),
            Err(_) => bad += 1,
        }
    }
    (out, bad)
}

/// Some comics are posted as loose pages. Put them in a CBZ of their own.
fn bind_pages(dir: &Path, name: &str) -> std::io::Result<Option<PathBuf>> {
    let mut pages: Vec<PathBuf> = walkdir::WalkDir::new(dir)
        .into_iter()
        .flatten()
        .filter(|e| e.file_type().is_file())
        .map(|e| e.into_path())
        .filter(|p| {
            let mut head = [0u8; 32];
            std::fs::File::open(p)
                .and_then(|mut f| std::io::Read::read(&mut f, &mut head))
                .is_ok_and(|n| archive::image_type(&head[..n]).is_some())
        })
        .collect();
    // A picture or two is a preview, not a comic
    if pages.len() < 5 {
        return Ok(None);
    }
    pages.sort_by(|a, b| archive::natural(&a.to_string_lossy(), &b.to_string_lossy()));
    let target = dir.join(format!("{name}.cbz"));
    let mut zip = zip::ZipWriter::new(
        std::fs::File::options()
            .write(true)
            .create_new(true)
            .open(&target)?,
    );
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (i, page) in pages.iter().enumerate() {
        let ext = page
            .extension()
            .map_or("jpg".into(), |e| e.to_string_lossy().to_lowercase());
        zip.start_file(format!("{:04}.{ext}", i + 1), options)
            .map_err(std::io::Error::other)?;
        zip.write_all(&std::fs::read(page)?)?;
    }
    zip.finish().map_err(std::io::Error::other)?.sync_all()?;
    Ok(Some(target))
}

/// Whether a name says enough to file by.
fn is_clear(p: &Parsed) -> bool {
    !key(&p.series).is_empty() && (p.number.is_some() || p.kind == Kind::Collected)
}

impl Acquire {
    /// The library folder downloads are filed in.
    async fn destination(&self) -> Result<(i64, PathBuf)> {
        let chosen = self
            .config
            .read()
            .ok()
            .and_then(|c| c.library.download_library);
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT id, path FROM libraries ORDER BY id IS NOT ?1, id LIMIT 1",
                    [chosen],
                    |r| Ok((r.get(0)?, PathBuf::from(r.get::<_, String>(1)?))),
                )
                .optional()
            })
            .await?
            .ok_or_else(|| {
                Error::BadRequest(
                    "Add a library folder first, so there is somewhere to put it".into(),
                )
            })
    }

    /// Look at every download that ended since last time.
    pub async fn settle(&self) -> Result<()> {
        let arrivals: Vec<(Arrival, String, Option<String>)> = self
            .db
            .write(|c| {
                let tx = c.transaction()?;
                // Downloads added by hand, and failed ones tried again, which
                // still are for the issue the first try was for
                tx.execute(
                    "INSERT INTO imports (job_id, issue_id, title, created_at, updated_at)
                     SELECT j.id, (SELECT issue_id FROM imports i WHERE i.title = j.name ORDER BY created_at DESC LIMIT 1), j.name, ?1, ?1
                     FROM usenet_jobs j WHERE j.status = 'completed' AND NOT EXISTS (SELECT 1 FROM imports WHERE job_id = j.id)",
                    [now()],
                )?;
                // Taken off the queue by someone
                tx.execute(
                    "UPDATE wanted SET state = 'ignored' WHERE state = 'downloading' AND issue_id IN (SELECT issue_id FROM imports
                       WHERE state = 'downloading' AND NOT EXISTS (SELECT 1 FROM usenet_jobs WHERE id = imports.job_id))",
                    [],
                )?;
                tx.execute(
                    "DELETE FROM imports WHERE state = 'downloading' AND NOT EXISTS (SELECT 1 FROM usenet_jobs WHERE id = imports.job_id)",
                    [],
                )?;
                let found = tx
                    .prepare(
                        "SELECT i.job_id, i.issue_id, i.title, COALESCE(j.storage, ''), j.status, j.fail_message
                         FROM imports i JOIN usenet_jobs j ON j.id = i.job_id
                         WHERE i.state = 'downloading' AND j.status IN ('completed', 'failed') ORDER BY j.completed_at",
                    )?
                    .query_map([], |r| {
                        Ok((
                            Arrival {
                                job: r.get(0)?,
                                issue: r.get(1)?,
                                title: r.get(2)?,
                                storage: PathBuf::from(r.get::<_, String>(3)?),
                            },
                            r.get(4)?,
                            r.get(5)?,
                        ))
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                tx.commit()?;
                Ok(found)
            })
            .await?;
        for (arrival, status, why) in arrivals {
            if status == "failed" {
                self.failed(
                    &arrival,
                    why.unwrap_or_else(|| "the download failed".into()),
                )
                .await?;
                continue;
            }
            let result = self.import(&arrival).await;
            let (state, note) = match result {
                Ok(n) => ("done", Some(format!("{n} filed"))),
                Err(e) => {
                    info!("\"{}\" needs a look: {e}", arrival.title);
                    ("review", Some(e.to_string()))
                }
            };
            self.note(&arrival, state, note).await?;
        }
        Ok(())
    }

    async fn note(&self, a: &Arrival, state: &'static str, note: Option<String>) -> Result<()> {
        let (job, storage) = (a.job.clone(), a.storage.to_string_lossy().into_owned());
        self.db
            .write(move |c| {
                c.execute(
                    "UPDATE imports SET state = ?2, note = ?3, storage = ?4, updated_at = ?5 WHERE job_id = ?1",
                    params![job, state, note, storage, now()],
                )
                .map(|_| ())
            })
            .await
    }

    /// Look for another release of an issue whose download failed.
    async fn failed(&self, a: &Arrival, why: String) -> Result<()> {
        self.note(a, "failed", Some(why.clone())).await?;
        let Some(issue) = a.issue else { return Ok(()) };
        let title = a.title.clone();
        self.db
            .write(move |c| {
                let tx = c.transaction()?;
                tx.execute(
                    "UPDATE wanted SET state = 'wanted', searched_at = NULL, note = ?2 WHERE issue_id = ?1 AND state = 'downloading'",
                    params![issue, format!("The last download failed: {why}")],
                )?;
                tx.execute("UPDATE candidates SET state = 'rejected' WHERE issue_id = ?1 AND title = ?2", params![issue, title])?;
                tx.commit()
            })
            .await?;
        self.start_looking();
        Ok(())
    }

    /// File what a download brought. Returns how many comics.
    async fn import(&self, a: &Arrival) -> Result<usize> {
        let _turn = self.library.scanning.lock().await;
        if !a.storage.is_dir() {
            return Err(Error::NotFound(
                "The downloaded files aren't there any more".into(),
            ));
        }
        let (dir, name) = (a.storage.clone(), "pages".to_string());
        let (comics, bad) = tokio::task::spawn_blocking(move || {
            let (mut comics, bad) = comics_in(&dir);
            if comics.is_empty() {
                match bind_pages(&dir, &name) {
                    Ok(Some(_)) => (comics, _) = comics_in(&dir),
                    Ok(None) => {}
                    Err(e) => warn!("Loose pages could not be put together: {e}"),
                }
            }
            (comics, bad)
        })
        .await
        .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
        if comics.is_empty() {
            return Err(Error::BadRequest(if bad > 0 {
                "The comic in it can't be read".into()
            } else {
                "There is no comic in it".into()
            }));
        }
        let target = match a.issue {
            Some(issue) => self.target(issue).await?,
            None => None,
        };
        let job = parse_name(&a.title);
        let many = comics.len() > 1;
        // Decide about all of them before moving any
        let mut plan = Vec::new();
        for comic in comics {
            let stem = comic
                .path
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            let mut own = parse_name(&stem);
            let scrambled = !is_clear(&own) || !stem.contains([' ', '_', '.', '-']);
            if let Some(info) = &comic.info {
                info.improve(&mut own);
            }
            let what = match (&target, many) {
                (Some(t), false) => {
                    let told =
                        comic.info.as_ref().is_some_and(|i| i.number.is_some()) || !scrambled;
                    let same_series = t.names.iter().any(|n| key(n) == key(&own.series));
                    if told
                        && same_series
                        && own
                            .number
                            .as_deref()
                            .is_some_and(|n| n != tidy_number(&t.number))
                    {
                        return Err(Error::BadRequest(format!(
                            "It was to be #{}, but the file says it is #{}",
                            t.number,
                            own.number.unwrap_or_default()
                        )));
                    }
                    Parsed::default()
                }
                _ if !scrambled || comic.info.as_ref().is_some_and(|i| i.series.is_some()) => own,
                _ if !many && is_clear(&job) => job.clone(),
                _ => {
                    return Err(Error::BadRequest(format!(
                        "It isn't clear what \"{stem}\" is"
                    )));
                }
            };
            // The download's name often knows the publisher
            let what = Parsed {
                publisher: what.publisher.clone().or(job.publisher.clone()),
                ..what
            };
            plan.push((comic, what));
        }
        let one = target.as_ref().filter(|_| !many).map(|t| t.issue);
        let mut n = 0;
        for (comic, what) in plan {
            self.file(comic, what, one).await?;
            n += 1;
        }
        self.finish(a).await?;
        Ok(n)
    }

    /// File one comic as `issue`, or as what its name says.
    async fn file(&self, comic: FoundComic, mut what: Parsed, issue: Option<i64>) -> Result<i64> {
        let (library, root) = self.destination().await?;
        let (parsed, info) = (what.clone(), comic.info.clone());
        let (issue, naming, have) = self
            .db
            .write(move |c| {
                let tx = c.transaction()?;
                let issue = match issue {
                    Some(i) => i,
                    None => store::place(&tx, &parsed, info.as_ref())?,
                };
                let naming = Naming::of_issue(&tx, issue)?;
                let have: bool = tx.query_row(
                    "SELECT EXISTS (SELECT 1 FROM files WHERE issue_id = ?1 AND state = 'ok')",
                    [issue],
                    |r| r.get(0),
                )?;
                tx.commit()?;
                Ok((issue, naming, have))
            })
            .await?;
        let naming =
            naming.ok_or_else(|| Error::NotFound("That issue isn't there any more".into()))?;
        if have {
            return Err(Error::Conflict(format!(
                "{} #{} is in the library already",
                naming.series, naming.number
            )));
        }
        let to = place_for(&root, &naming, comic.ext);
        let m = Move {
            file: 0,
            from: comic.path.to_string_lossy().into_owned(),
            to: to.to_string_lossy().into_owned(),
        };
        let batch = uuid::Uuid::new_v4().simple().to_string();
        self.library.carry_out(&batch, "import", m).await?;
        let examined = {
            let (to, root) = (to.clone(), root.clone());
            tokio::task::spawn_blocking(move || scan::examine(&to, &root))
                .await
                .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
                .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
        };
        if what.series.is_empty() {
            what = examined.parsed.clone();
        }
        self.db
            .write(move |c| {
                let tx = c.transaction()?;
                let examined = scan::Examined {
                    parsed: what,
                    ..examined
                };
                let (file, _) = scan::record(&tx, library, &examined)?;
                // It is known what this is, whatever its name says
                tx.execute(
                    "UPDATE files SET issue_id = ?2, locked = 1 WHERE id = ?1",
                    [file, issue],
                )?;
                tx.execute("DELETE FROM wanted WHERE issue_id = ?1", [issue])?;
                tx.execute(
                    "DELETE FROM candidates WHERE issue_id = ?1 AND state = 'waiting'",
                    [issue],
                )?;
                store::prune(&tx)?;
                tx.commit()
            })
            .await?;
        info!("Filed {}", to.display());
        Ok(issue)
    }

    /// Clear away what is left of a filed download: notes, previews. A comic
    /// that is still there keeps the folder.
    async fn finish(&self, a: &Arrival) -> Result<()> {
        self.library.scanned.send_modify(|n| *n += 1);
        let complete = PathBuf::from(self.usenet.usenet_config().complete_dir);
        let dir = a.storage.clone();
        let _ = tokio::task::spawn_blocking(move || {
            let inside =
                dir.starts_with(&complete) && dir != complete && !complete.as_os_str().is_empty();
            let (left, bad) = comics_in(&dir);
            if inside
                && left.is_empty()
                && bad == 0
                && let Err(e) = std::fs::remove_dir_all(&dir)
            {
                warn!("{} could not be cleared: {e}", dir.display());
            }
        })
        .await;
        Ok(())
    }

    /// File a download someone told what it is.
    pub async fn file_by_hand(&self, job: String, what: Parsed) -> Result<()> {
        let arrival = self.review(job).await?;
        let _turn = self.library.scanning.lock().await;
        let dir = arrival.storage.clone();
        let (mut comics, _) = tokio::task::spawn_blocking(move || comics_in(&dir))
            .await
            .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
        if comics.len() != 1 {
            return Err(Error::BadRequest(match comics.len() {
                0 => "There is no readable comic in it".into(),
                n => format!(
                    "There are {n} comics in it; move them to a library folder yourself and scan"
                ),
            }));
        }
        self.file(comics.remove(0), what, None).await?;
        self.finish(&arrival).await?;
        self.note(&arrival, "done", Some("filed by hand".into()))
            .await
    }

    /// File a waiting download again, after what was in its way is gone.
    pub async fn retry_import(&self, job: String) -> Result<()> {
        let arrival = self.review(job).await?;
        match self.import(&arrival).await {
            Ok(n) => {
                self.note(&arrival, "done", Some(format!("{n} filed")))
                    .await
            }
            Err(e) => {
                self.note(&arrival, "review", Some(e.to_string())).await?;
                Err(e)
            }
        }
    }

    async fn review(&self, job: String) -> Result<Arrival> {
        self.db
            .read(move |c| {
                c.query_row(
                    "SELECT job_id, issue_id, title, COALESCE(storage, '') FROM imports WHERE job_id = ?1 AND state = 'review'",
                    [job],
                    |r| {
                        Ok(Arrival {
                            job: r.get(0)?,
                            issue: r.get(1)?,
                            title: r.get(2)?,
                            storage: PathBuf::from(r.get::<_, String>(3)?),
                        })
                    },
                )
                .optional()
            })
            .await?
            .ok_or_else(|| Error::NotFound("That download isn't waiting any more".into()))
    }

    pub async fn run_imports(self) {
        let mut ended = self.usenet.ended.subscribe();
        loop {
            if let Err(e) = self.settle().await {
                warn!("Filing downloads failed: {e}");
            }
            // Also now and then, for what was deleted or missed
            tokio::select! {
                r = ended.recv() => if matches!(r, Err(tokio::sync::broadcast::error::RecvError::Closed)) { return },
                _ = tokio::time::sleep(Duration::from_secs(300)) => {}
            }
        }
    }

    pub(super) async fn waiting_target(
        &self,
        id: i64,
    ) -> Result<Option<(Target, String, String, String)>> {
        self.db
            .read(move |c| {
                let row: Option<(i64, String, String, String)> = c
                    .query_row(
                        "SELECT issue_id, indexer_id, title, link FROM candidates WHERE id = ?1 AND state = 'waiting'",
                        [id],
                        |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                    )
                    .optional()?;
                let Some((issue, indexer, title, link)) = row else {
                    return Ok(None);
                };
                Ok(Target::load(c, issue)?.map(|t| (t, indexer, title, link)))
            })
            .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::acquire::{Found, update_wanted};
    use crate::comics::archive::tests::{Temp, page, write_cbz};
    use crate::config::models::IndexerConfig;
    use crate::indexers::Indexers;
    use crate::library::tests::library;
    use crate::usenet::Usenet;
    use wiremock::matchers::{method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn service(t: &Temp) -> Acquire {
        let (lib, _) = library(t).await;
        {
            let mut c = lib.config.write().unwrap();
            c.usenet.enabled = true;
            c.usenet.complete_dir = t.0.join("complete").to_string_lossy().into();
            c.usenet.incomplete_dir = t.0.join("incomplete").to_string_lossy().into();
        }
        let (config, db) = (lib.config.clone(), lib.db.clone());
        let usenet = Usenet::new(config.clone(), db.clone());
        Acquire::new(
            config.clone(),
            db.clone(),
            lib,
            Indexers::new(config, db),
            usenet,
        )
    }

    async fn job(a: &Acquire, t: &Temp, id: &str, name: &str) -> PathBuf {
        let dir = t.0.join("complete").join(id);
        std::fs::create_dir_all(&dir).unwrap();
        let (id, name, storage) = (
            id.to_string(),
            name.to_string(),
            dir.to_string_lossy().into_owned(),
        );
        a.db.write(move |c| {
            c.execute(
                "INSERT INTO usenet_jobs (id, name, priority, status, position, nzb_hash, nzb, added_at, completed_at, total_bytes, work_dir, storage)
                 VALUES (?1, ?2, 'normal', 'completed', 0, ?1, x'', 0, 1, 1, '', ?3)",
                params![id, name, storage],
            )
            .map(|_| ())
        })
        .await
        .unwrap();
        dir
    }

    async fn all(a: &Acquire, sql: &'static str) -> Vec<String> {
        a.db.read(move |c| c.prepare(sql)?.query_map([], |r| r.get(0))?.collect())
            .await
            .unwrap()
    }

    fn slashes(s: &str) -> String {
        s.replace('\\', "/")
    }

    #[actix_web::test]
    async fn a_release_lands_under_its_proper_name() {
        let t = Temp::new();
        let a = service(&t).await;
        // As the sample NZB: a good release name, a scrambled file name
        let book = job(
            &a,
            &t,
            "one",
            "DC.Comics-Batman.Off-World.Vol.01.2025.HYBRID.COMIC",
        )
        .await;
        write_cbz(&book.join("4f1c0a9be2.cbr"), 6, None);
        std::fs::write(book.join("readme.nfo"), b"hi").unwrap();
        // Loose pages
        let loose = job(&a, &t, "two", "Saga.007.2012.Digital").await;
        for n in 1..=6 {
            std::fs::write(loose.join(format!("p{n}.jpg")), page(n)).unwrap();
        }
        // No telling what this is
        let odd = job(&a, &t, "three", "a8d7f6a8d7f6").await;
        write_cbz(&odd.join("zzz.cbz"), 3, None);
        a.settle().await.unwrap();
        let files = all(&a, "SELECT path FROM files ORDER BY path").await;
        let files: Vec<String> = files
            .iter()
            .map(|f| slashes(f.rsplit_once("comics").unwrap().1))
            .collect();
        assert_eq!(
            files,
            [
                "/DC Comics/Batman Off-World/Batman Off-World Vol. 01 (2025).cbz",
                "/Other/Saga/Saga #007.cbz"
            ]
        );
        assert_eq!(
            all(&a, "SELECT s.name || '|' || i.kind || '|' || i.number FROM files f JOIN issues i ON i.id = f.issue_id
                     JOIN runs r ON r.id = i.run_id JOIN series s ON s.id = r.series_id ORDER BY 1").await,
            ["Batman Off-World|collected|1", "Saga|issue|7"]
        );
        assert!(!book.exists(), "book");
        assert!(!loose.exists(), "loose");
        assert!(odd.join("zzz.cbz").exists(), "waits untouched");
        assert_eq!(
            all(&a, "SELECT job_id || state FROM imports ORDER BY 1").await,
            ["onedone", "threereview", "twodone"]
        );

        // Someone knows
        let what = Parsed {
            series: "Hawkeye".into(),
            number: Some("3".into()),
            ..Default::default()
        };
        a.file_by_hand("three".into(), what.clone()).await.unwrap();
        assert!(!odd.exists());
        assert!(a.file_by_hand("three".into(), what).await.is_err());

        // The same comic again is not put over the first
        let again = job(&a, &t, "four", "Saga.007.2012.Digital-Other").await;
        write_cbz(&again.join("Saga 007 (2012).cbz"), 9, None);
        a.settle().await.unwrap();
        assert!(again.join("Saga 007 (2012).cbz").exists());
        assert_eq!(
            all(&a, "SELECT state FROM imports WHERE job_id = 'four'").await,
            ["review"]
        );
        // A scan afterwards agrees with all of it
        a.library.scan(1).await.unwrap();
        assert_eq!(a.library.scan_progress().total, 0);
    }

    #[actix_web::test]
    async fn a_followed_run_is_searched_and_only_sure_hits_are_taken() {
        let t = Temp::new();
        let server = MockServer::start().await;
        let a = service(&t).await;
        a.config.write().unwrap().indexers = vec![IndexerConfig {
            id: "ix".into(),
            name: "Test".into(),
            url: server.uri(),
            ..Default::default()
        }];
        Mock::given(method("GET"))
            .and(query_param("t", "caps"))
            .respond_with(ResponseTemplate::new(200).set_body_string(
                r#"<caps><limits max="100" default="100"/><searching><search available="yes" supportedParams="q"/></searching>
                   <categories><category id="7000" name="Books"><subcat id="7030" name="Comics"/></category></categories></caps>"#,
            ))
            .mount(&server)
            .await;
        let item = |title: &str| {
            format!(
                r#"<item><title>{title}</title><guid>{title}</guid><link>{0}/nzb?{1}</link><enclosure url="{0}/nzb?{1}" length="60000000" type="application/x-nzb"/></item>"#,
                server.uri(),
                key(title)
            )
        };
        let rss = |items: String| {
            ResponseTemplate::new(200)
                .set_body_string(format!("<rss><channel>{items}</channel></rss>"))
        };
        Mock::given(query_param("q", "Batman 001"))
            .respond_with(rss(item("Batman 001 (2016) (Digital)")
                + &item("Batman 001 (2011)")
                + &item("Batman Vol. 1 (2016)")))
            .mount(&server)
            .await;
        Mock::given(query_param("q", "Batman 002"))
            .respond_with(rss(item("Batman 002")))
            .mount(&server)
            .await;
        Mock::given(path("/nzb"))
            .respond_with(|r: &wiremock::Request| {
                // The same NZB twice would be refused
                ResponseTemplate::new(200).set_body_string(format!(
                    r#"<?xml version="1.0"?><nzb xmlns="http://www.newzbin.com/DTD/2003/nzb"><file poster="p" date="1" subject="&quot;a.cbz&quot; yEnc (1/1)">
                       <groups><group>alt.test</group></groups><segments><segment bytes="100" number="1">{}@y</segment></segments></file></nzb>"#,
                    r.url.query().unwrap_or_default()
                ))
            })
            .expect(4)
            .mount(&server)
            .await;
        a.db.write(|c| {
            c.execute_batch(
                "INSERT INTO series (id, name, key, created_at) VALUES (1, 'Batman', 'batman', 0);
                 INSERT INTO runs (id, series_id, name, year, source_id, created_at) VALUES (1, 1, 'Batman', 2016, 'cv:3', 0);
                 INSERT INTO issues (id, run_id, number, sort, store_date, source_id, created_at) VALUES
                    (1, 1, '1', 1, '2016-06-15', 'cv:31', 0), (2, 1, '2', 2, '2016-07-06', 'cv:32', 0), (3, 1, '3', 3, '2999-01-01', 'cv:33', 0);
                 INSERT INTO follows (run_id, added_at) VALUES (1, 0);",
            )?;
            update_wanted(c)
        })
        .await
        .unwrap();
        assert_eq!(
            all(&a, "SELECT CAST(issue_id AS TEXT) FROM wanted ORDER BY 1").await,
            ["1", "2"],
            "3 isn't out yet"
        );
        assert!(
            matches!(a.get(1).await.unwrap(), Found::Grabbed { title } if title.contains("2016"))
        );
        assert_eq!(
            a.get(2).await.unwrap(),
            Found::Asked { count: 1 },
            "no year, so it isn't sure"
        );
        assert_eq!(
            all(&a, "SELECT issue_id || state FROM wanted ORDER BY 1").await,
            ["1downloading", "2wanted"]
        );
        assert_eq!(a.usenet.queue_list().unwrap().1.len(), 1);
        let on_its_way = a.downloading().await.unwrap();
        assert_eq!(on_its_way.len(), 1);
        assert_eq!(on_its_way[0]["issue"], 1);
        assert_eq!(on_its_way[0]["progress"], 0.0);
        // Nobody has to ask for the next ones: added together, one search by
        // name finds what it can, and the rest is looked for one by one
        Mock::given(query_param("q", "Batman"))
            .respond_with(rss(
                item("Batman 004 (2016) (Digital)") + &item("Batman 005 (2016) (Digital)")
            ))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(query_param("q", "Batman 006"))
            .respond_with(ResponseTemplate::new(500))
            .up_to_n_times(1)
            .mount(&server)
            .await;
        Mock::given(query_param("q", "Batman 006"))
            .respond_with(rss(item("Batman 006 (2016) (Digital)")))
            .mount(&server)
            .await;
        a.db.write(|c| {
            c.execute_batch(
                "INSERT INTO issues (id, run_id, number, sort, store_date, source_id, created_at) VALUES
                    (4, 1, '4', 4, '2016-08-01', 'cv:34', 0), (5, 1, '5', 5, '2016-08-15', 'cv:35', 0), (6, 1, '6', 6, '2016-09-01', 'cv:36', 0);",
            )?;
            update_wanted(c)
        })
        .await
        .unwrap();
        assert_eq!(a.getting(1).await.unwrap()["issues"]["6"], "queued");
        assert!(a.get_fresh().await.is_err(), "the indexer broke down");
        let now = a.getting(1).await.unwrap()["issues"].clone();
        assert_eq!(
            now,
            serde_json::json!({ "1": "downloading", "2": "asking", "4": "downloading", "5": "downloading",
                                "6": "searching" }),
            "6 wasn't looked for, so it stays"
        );
        a.db.write(|c| c.execute("DELETE FROM indexer_health", []).map(|_| ()))
            .await
            .unwrap();
        assert_eq!(a.get_fresh().await.unwrap(), 1);
        assert_eq!(a.get_fresh().await.unwrap(), 0);
        a.db.write(|c| {
            c.execute("DELETE FROM wanted WHERE issue_id > 3", [])
                .map(|_| ())
        })
        .await
        .unwrap();
        // Someone took it off the queue: that isn't fought
        let id = a.usenet.queue_list().unwrap().1[0].id.clone();
        a.usenet.delete_job(&id, true).await.unwrap();
        a.settle().await.unwrap();
        assert_eq!(
            all(&a, "SELECT issue_id || state FROM wanted ORDER BY 1").await,
            ["1ignored", "2wanted"]
        );
        assert_eq!(a.downloading().await.unwrap().len(), 3, "4, 5 and 6");
    }
}
