//! Naming and moving comics: `Publisher/Series (Year)/Series (Year) #001.cbz`.
//!
//! Files that are there already only move when someone approved exactly that
//! move. Nothing is ever overwritten, no comic is ever deleted, and every move
//! is written down and can be undone.

use std::collections::HashSet;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};

use actix_web::{HttpRequest, HttpResponse, get, post, web};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tracing::{info, warn};

use super::Library;
use super::store::{now, year_of};
use crate::http_error::{Error, Result};
use crate::users::{self, Permission};

/// What a comic's name is made of.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Naming {
    pub publisher: Option<String>,
    pub series: String,
    pub run_year: Option<i32>,
    pub kind: String,
    pub number: String,
    pub title: Option<String>,
    /// The year it came out.
    pub year: Option<i32>,
}

/// One part of a path, safe on every system.
fn part(text: &str) -> String {
    let mut out = String::new();
    for c in text.replace(": ", " - ").chars() {
        match c {
            '/' | '\\' | ':' | '|' => out.push('-'),
            '"' => out.push('\''),
            '<' | '>' | '?' | '*' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let mut out = out.split_whitespace().collect::<Vec<_>>().join(" ");
    if out.chars().count() > 110 {
        out = out.chars().take(110).collect();
    }
    // Windows drops dots and spaces at the end, and keeps some names to itself
    let out = out
        .trim_end_matches(['.', ' '])
        .trim_start_matches(['.', ' '])
        .to_string();
    let stem = out.split('.').next().unwrap_or("").to_uppercase();
    let reserved = matches!(stem.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || (stem.len() == 4
            && (stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.ends_with(|c: char| c.is_ascii_digit()));
    if out.is_empty() || reserved {
        format!("_{out}")
    } else {
        out
    }
}

/// "7" as "007", so files sort as they are read.
fn padded(number: &str, width: usize) -> String {
    let (sign, rest) = match number.strip_prefix('-') {
        Some(r) => ("-", r),
        None => ("", number),
    };
    let digits = rest.chars().take_while(char::is_ascii_digit).count();
    if digits == 0 {
        return number.to_string();
    }
    format!("{sign}{}{rest}", "0".repeat(width.saturating_sub(digits)))
}

impl Naming {
    pub fn of_issue(c: &Connection, issue: i64) -> rusqlite::Result<Option<Self>> {
        c.query_row(
            "SELECT COALESCE(s.publisher, r.publisher), s.name, r.year, i.kind, i.number, i.title, i.cover_date
             FROM issues i JOIN runs r ON r.id = i.run_id JOIN series s ON s.id = r.series_id WHERE i.id = ?1",
            [issue],
            |r| {
                Ok(Self {
                    publisher: r.get(0)?,
                    series: r.get(1)?,
                    run_year: r.get(2)?,
                    kind: r.get(3)?,
                    number: r.get(4)?,
                    title: r.get(5)?,
                    year: r.get::<_, Option<String>>(6)?.as_deref().and_then(year_of),
                })
            },
        )
        .optional()
    }

    /// Without the year its run began, two runs would share a folder, and the
    /// new name would say less than the old one may.
    fn unsure(&self) -> bool {
        self.kind != "collected" && self.run_year.is_none()
    }

    /// Its place under a library's folder, without the extension.
    pub fn path(&self) -> PathBuf {
        let publisher = part(self.publisher.as_deref().unwrap_or("Other"));
        let with_year = |name: &str, year: Option<i32>| match year {
            Some(y) => format!("{name} ({y})"),
            None => name.to_string(),
        };
        let run = with_year(&self.series, self.run_year);
        let numbered = |width| {
            if self
                .number
                .contains(|c: char| c.is_ascii_digit() || c == '½')
            {
                format!("#{}", padded(&self.number, width))
            } else {
                self.number.clone()
            }
        };
        let (folder, file) = match self.kind.as_str() {
            "collected" => {
                let number = self.number.parse::<f64>().is_ok() && self.number.len() < 4;
                let mut name = self.series.clone();
                if number {
                    name += &format!(" Vol. {}", padded(&self.number, 2));
                }
                match &self.title {
                    Some(t) if !t.eq_ignore_ascii_case(&self.series) => name += &format!(" - {t}"),
                    None if !number && year_of(&self.number).is_none() => {
                        name += &format!(" - {}", self.number)
                    }
                    // The word keeps it a book to whoever reads the name
                    _ if !number => name += " TPB",
                    _ => {}
                }
                (self.series.clone(), with_year(&name, self.year))
            }
            "annual" => (run.clone(), format!("{run} Annual {}", numbered(1))),
            "special" => (run.clone(), format!("{run} Special {}", numbered(1))),
            _ => (run.clone(), format!("{run} {}", numbered(3))),
        };
        PathBuf::from(publisher)
            .join(part(&folder))
            .join(part(&file))
    }
}

/// `base` with its extension, or with " (2)" and so on when that is taken.
fn free_name(base: &Path, ext: &str, taken: impl Fn(&Path) -> bool) -> PathBuf {
    let name = base
        .file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned();
    (1..)
        .map(|n| {
            let suffix = if n == 1 {
                String::new()
            } else {
                format!(" ({n})")
            };
            base.with_file_name(format!("{name}{suffix}.{ext}"))
        })
        .find(|p| !taken(p))
        .unwrap_or_else(|| base.to_path_buf())
}

/// A free place for a new comic under `root`.
pub fn place_for(root: &Path, naming: &Naming, ext: &str) -> PathBuf {
    free_name(&root.join(naming.path()), ext, |p| p.exists())
}

fn digest(path: &Path) -> std::io::Result<Vec<u8>> {
    let mut f = std::fs::File::open(path)?;
    let mut hash = Sha256::new();
    std::io::copy(&mut f, &mut hash)?;
    Ok(hash.finalize().to_vec())
}

/// Copy `from` to the new file `to` and make sure every byte arrived.
fn copy_checked(from: &Path, to: &Path) -> std::io::Result<()> {
    let mut source = std::fs::File::open(from)?;
    let modified = source.metadata()?.modified().ok();
    let mut target = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(to)?;
    let result = (|| {
        let mut hash = Sha256::new();
        let mut buf = vec![0u8; 1 << 20];
        loop {
            let n = source.read(&mut buf)?;
            if n == 0 {
                break;
            }
            hash.update(&buf[..n]);
            target.write_all(&buf[..n])?;
        }
        target.sync_all()?;
        if let Some(m) = modified {
            let _ = target.set_modified(m);
        }
        drop(target);
        if digest(to)? != hash.finalize().to_vec() {
            return Err(std::io::Error::other("the copy came out different"));
        }
        Ok(())
    })();
    if result.is_err() {
        // Only the copy made just now
        let _ = std::fs::remove_file(to);
    }
    result
}

/// Move a file without ever replacing another. Until the new one is in place
/// and whole, the old one stays.
pub fn safe_move(from: &Path, to: &Path) -> std::io::Result<()> {
    if !from.is_file() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "the file isn't there any more",
        ));
    }
    if to.exists() {
        // Another spelling of the same name, where case doesn't count
        if from != to
            && from.parent() == to.parent()
            && from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
            && std::fs::canonicalize(from)? == std::fs::canonicalize(to)?
        {
            return std::fs::rename(from, to);
        }
        return Err(std::io::Error::new(
            std::io::ErrorKind::AlreadyExists,
            "a file of that name is there already",
        ));
    }
    if let Some(parent) = to.parent() {
        std::fs::create_dir_all(parent)?;
    }
    // A second name for the same file fails when the name is taken; a rename
    // would replace what is there
    match std::fs::hard_link(from, to) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => return Err(e),
        // Another drive, or one without links
        Err(_) => copy_checked(from, to)?,
    }
    if let Err(e) = std::fs::remove_file(from) {
        // Open elsewhere or read-only: leave things as they were
        let _ = std::fs::remove_file(to);
        return Err(e);
    }
    Ok(())
}

/// Remove folders a move left empty, up to the library's own.
fn tidy(mut dir: Option<&Path>, root: &Path) {
    while let Some(d) = dir {
        // Fails on a folder with anything in it
        if d == root || !d.starts_with(root) || std::fs::remove_dir(d).is_err() {
            return;
        }
        dir = d.parent();
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Move {
    pub file: i64,
    pub from: String,
    pub to: String,
}

/// Every move that would put a library in order.
fn plan(c: &Connection, library: i64, root: &Path) -> rusqlite::Result<Vec<Move>> {
    let files: Vec<(i64, String, String, i64)> = c
        .prepare(
            "SELECT id, path, format, issue_id FROM files WHERE library_id = ?1 AND state = 'ok' AND issue_id IS NOT NULL
             ORDER BY pages DESC, id",
        )?
        .query_map([library], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let lower = |p: &Path| p.to_string_lossy().to_lowercase();
    let mut wanted = Vec::new();
    // Names of files that stay, and of files that are given one here
    let mut taken: HashSet<String> = HashSet::new();
    for (id, path, format, issue) in files {
        let Some(naming) = Naming::of_issue(c, issue)? else {
            continue;
        };
        if naming.unsure() {
            continue;
        }
        let (path, base) = (PathBuf::from(path), root.join(naming.path()));
        // "… (2)" is as right as "…" when two files are one issue
        let stem = |p: &Path| {
            p.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        };
        let (have, want) = (
            stem(&path),
            base.file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
        );
        let copy = have.strip_prefix(&want).is_some_and(|rest| {
            rest.is_empty()
                || (rest.starts_with(" (")
                    && rest.ends_with(')')
                    && rest[2..rest.len() - 1].parse::<u8>().is_ok())
        });
        let right_ext = path
            .extension()
            .is_some_and(|e| e.to_string_lossy() == format);
        if path.parent() == base.parent() && copy && right_ext {
            taken.insert(lower(&path));
            continue;
        }
        wanted.push((id, path, base, format));
    }
    let moving: HashSet<String> = wanted.iter().map(|(_, p, ..)| lower(p)).collect();
    Ok(wanted
        .into_iter()
        .map(|(id, path, base, format)| {
            let to = free_name(&base, &format, |p| {
                let name = lower(p);
                taken.contains(&name)
                    || (name != lower(&path) && (moving.contains(&name) || p.exists()))
            });
            taken.insert(lower(&to));
            Move {
                file: id,
                from: path.to_string_lossy().into_owned(),
                to: to.to_string_lossy().into_owned(),
            }
        })
        .collect())
}

impl Library {
    async fn root(&self, id: i64) -> Result<PathBuf> {
        self.db
            .read(move |c| {
                c.query_row("SELECT path FROM libraries WHERE id = ?1", [id], |r| {
                    r.get::<_, String>(0)
                })
                .optional()
            })
            .await?
            .map(PathBuf::from)
            .ok_or_else(|| Error::NotFound("No such library folder".into()))
    }

    pub async fn organize_plan(&self, id: i64) -> Result<(PathBuf, Vec<Move>)> {
        let root = self.root(id).await?;
        let at = root.clone();
        Ok((root, self.db.read(move |c| plan(c, id, &at)).await?))
    }

    /// Move one file and write it down.
    pub(crate) async fn carry_out(&self, batch: &str, reason: &'static str, m: Move) -> Result<()> {
        let (from, to) = (PathBuf::from(&m.from), PathBuf::from(&m.to));
        {
            let (from, to) = (from.clone(), to.clone());
            tokio::task::spawn_blocking(move || safe_move(&from, &to))
                .await
                .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
                .map_err(|e| Error::Conflict(format!("{}: {e}", m.from)))?;
        }
        let batch = batch.to_string();
        let noted = self
            .db
            .write(move |c| {
                let tx = c.transaction()?;
                if m.file > 0 {
                    tx.execute("UPDATE files SET path = ?2 WHERE id = ?1", params![m.file, m.to])?;
                }
                tx.execute(
                    "INSERT INTO file_moves (batch, file_id, from_path, to_path, reason, at) VALUES (?1, NULLIF(?2, 0), ?3, ?4, ?5, ?6)",
                    params![batch, m.file, m.from, m.to, reason, now()],
                )?;
                tx.commit()
            })
            .await;
        if let Err(e) = noted {
            // A move nobody knows of couldn't be undone later
            let back = tokio::task::spawn_blocking(move || safe_move(&to, &from)).await;
            if !matches!(back, Ok(Ok(()))) {
                warn!("A moved file could not be put back; the next scan will find it");
            }
            return Err(e);
        }
        Ok(())
    }

    /// Do the approved moves that still are what the plan says.
    async fn organize(&self, id: i64, approved: Vec<Move>) -> Result<Value> {
        let _turn = self.scanning.lock().await;
        let (root, planned) = self.organize_plan(id).await?;
        let batch = uuid::Uuid::new_v4().simple().to_string();
        let (mut moved, mut problems) = (0, Vec::new());
        for m in approved {
            if !planned.contains(&m) {
                problems.push(format!("{}: changed since the preview", m.from));
                continue;
            }
            let old = PathBuf::from(&m.from);
            match self.carry_out(&batch, "organize", m).await {
                Ok(()) => {
                    moved += 1;
                    tidy(old.parent(), &root);
                }
                Err(e) => problems.push(e.to_string()),
            }
        }
        info!("Organized {moved} comics, {} problems", problems.len());
        Ok(json!({ "batch": batch, "moved": moved, "problems": problems }))
    }

    /// Put a batch of moves back, the last one first.
    async fn undo(&self, batch: String) -> Result<Value> {
        let _turn = self.scanning.lock().await;
        let moves: Vec<(i64, Option<i64>, String, String)> = self
            .db
            .read(move |c| {
                c.prepare(
                    "SELECT id, file_id, from_path, to_path FROM file_moves
                     WHERE batch = ?1 AND reason = 'organize' AND undone_at IS NULL ORDER BY id DESC",
                )?
                .query_map([batch], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect()
            })
            .await?;
        if moves.is_empty() {
            return Err(Error::NotFound("There is nothing to undo".into()));
        }
        let roots: Vec<PathBuf> = self
            .db
            .read(|c| {
                c.prepare("SELECT path FROM libraries")?
                    .query_map([], |r| r.get::<_, String>(0))?
                    .collect::<rusqlite::Result<Vec<_>>>()
            })
            .await?
            .into_iter()
            .map(PathBuf::from)
            .collect();
        let (mut undone, mut problems) = (0, Vec::new());
        for (id, file, from, to) in moves {
            let (a, b) = (PathBuf::from(&to), PathBuf::from(&from));
            let result = tokio::task::spawn_blocking(move || safe_move(&a, &b))
                .await
                .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
            if let Err(e) = result {
                problems.push(format!("{to}: {e}"));
                continue;
            }
            let moved = PathBuf::from(&to);
            self.db
                .write(move |c| {
                    let tx = c.transaction()?;
                    if let Some(file) = file {
                        tx.execute(
                            "UPDATE files SET path = ?2 WHERE id = ?1",
                            params![file, from],
                        )?;
                    }
                    tx.execute(
                        "UPDATE file_moves SET undone_at = ?2 WHERE id = ?1",
                        [id, now()],
                    )?;
                    tx.commit()
                })
                .await?;
            if let Some(root) = roots.iter().find(|r| moved.starts_with(r)) {
                tidy(moved.parent(), root);
            }
            undone += 1;
        }
        Ok(json!({ "undone": undone, "problems": problems }))
    }
}

#[derive(Deserialize)]
struct PlanQuery {
    library: i64,
}

/// What would move where. Nothing moves yet.
#[get("/organize")]
async fn preview(
    req: HttpRequest,
    lib: web::Data<Library>,
    q: web::Query<PlanQuery>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (root, moves) = lib.organize_plan(q.library).await?;
    let library = q.library;
    // Left alone until someone says which run they are
    let unsure: i64 = lib
        .db
        .read(move |c| {
            c.query_row(
                "SELECT COUNT(*) FROM files f JOIN issues i ON i.id = f.issue_id JOIN runs r ON r.id = i.run_id
                 WHERE f.library_id = ?1 AND f.state = 'ok' AND i.kind <> 'collected' AND r.year IS NULL",
                [library],
                |r| r.get(0),
            )
        })
        .await?;
    Ok(HttpResponse::Ok()
        .json(json!({ "root": root.to_string_lossy(), "moves": moves, "unsure": unsure })))
}

#[derive(Deserialize)]
struct Approved {
    library: i64,
    moves: Vec<Move>,
}

#[post("/organize")]
async fn apply(
    req: HttpRequest,
    lib: web::Data<Library>,
    body: web::Json<Approved>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (lib, body) = (lib.get_ref().clone(), body.into_inner());
    // On its own, so that closing the page doesn't stop it halfway
    let done = actix_web::rt::spawn(async move { lib.organize(body.library, body.moves).await });
    Ok(HttpResponse::Ok().json(done.await.map_err(|e| color_eyre::eyre::eyre!("{e}"))??))
}

#[get("/organize/history")]
async fn history(req: HttpRequest, lib: web::Data<Library>) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let all: Vec<Value> = lib
        .db
        .read(|c| {
            c.prepare(
                "SELECT batch, MIN(at), COUNT(*), SUM(undone_at IS NOT NULL), reason FROM file_moves WHERE reason = 'organize'
                 GROUP BY batch ORDER BY MIN(id) DESC LIMIT 50",
            )?
            .query_map([], |r| {
                Ok(json!({ "batch": r.get::<_, String>(0)?, "at": r.get::<_, i64>(1)?, "moves": r.get::<_, i64>(2)?,
                           "undone": r.get::<_, i64>(3)? }))
            })?
            .collect()
        })
        .await?;
    Ok(HttpResponse::Ok().json(all))
}

#[post("/organize/{batch}/undo")]
async fn undo_route(
    req: HttpRequest,
    lib: web::Data<Library>,
    batch: web::Path<String>,
) -> Result<HttpResponse> {
    users::require(&req, Permission::LibraryManage).await?;
    let (lib, batch) = (lib.get_ref().clone(), batch.into_inner());
    let done = actix_web::rt::spawn(async move { lib.undo(batch).await });
    Ok(HttpResponse::Ok().json(done.await.map_err(|e| color_eyre::eyre::eyre!("{e}"))??))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(preview)
        .service(apply)
        .service(history)
        .service(undo_route);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::{Temp, write_cbz};
    use crate::comics::filename::{key, parse_path};
    use crate::library::tests::library;

    fn naming(kind: &str, number: &str) -> Naming {
        Naming {
            publisher: Some("DC Comics".into()),
            series: "Batman".into(),
            run_year: Some(2016),
            kind: kind.into(),
            number: number.into(),
            title: None,
            year: Some(2018),
        }
    }

    #[test]
    fn names_read_back_as_what_they_are() {
        let book = Naming {
            series: "Batman: Off-World".into(),
            title: Some("What/If?".into()),
            ..naming("collected", "1")
        };
        for (n, want) in [
            (
                naming("issue", "7"),
                "DC Comics/Batman (2016)/Batman (2016) #007",
            ),
            (
                naming("issue", "1.5"),
                "DC Comics/Batman (2016)/Batman (2016) #001.5",
            ),
            (
                naming("issue", "-1"),
                "DC Comics/Batman (2016)/Batman (2016) #-001",
            ),
            (
                naming("annual", "2"),
                "DC Comics/Batman (2016)/Batman (2016) Annual #2",
            ),
            (
                book,
                "DC Comics/Batman - Off-World/Batman - Off-World Vol. 01 - What-If (2018)",
            ),
        ] {
            let path = n.path();
            assert_eq!(path.to_string_lossy().replace('\\', "/"), want);
            let root = Path::new("/comics");
            let back = parse_path(
                &root.join(&path).with_file_name(format!(
                    "{}.cbz",
                    path.file_name().unwrap().to_string_lossy()
                )),
                root,
            );
            assert_eq!(key(&back.series), key(&n.series), "{back:?}");
            assert_eq!(back.kind.as_str(), n.kind, "{back:?}");
            assert_eq!(back.number.as_deref(), Some(n.number.as_str()), "{back:?}");
        }
        for bad in ["CON", "nul.cbz", "...", "a<b>?"] {
            let p = part(bad);
            assert!(!p.ends_with('.') && p != bad, "{p}");
        }
    }

    #[test]
    fn moves_never_replace_a_file() {
        let t = Temp::new();
        let (a, b) = (t.0.join("a.cbz"), t.0.join("new/b.cbz"));
        std::fs::write(&a, b"first").unwrap();
        safe_move(&a, &b).unwrap();
        assert!(!a.exists());
        std::fs::write(&a, b"second").unwrap();
        assert!(safe_move(&a, &b).is_err());
        assert_eq!(std::fs::read(&a).unwrap(), b"second");
        assert_eq!(std::fs::read(&b).unwrap(), b"first");
        // Only the case changes
        let c = t.0.join("new/B.cbz");
        safe_move(&b, &c).unwrap();
        let names: Vec<String> = std::fs::read_dir(t.0.join("new"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, ["B.cbz"]);
        // Across drives it is a checked copy, which doesn't replace either
        assert!(copy_checked(&a, &c).is_err());
        copy_checked(&a, &t.0.join("copy")).unwrap();
        assert_eq!(std::fs::read(t.0.join("copy")).unwrap(), b"second");
        assert_eq!(std::fs::read(&c).unwrap(), b"first");
    }

    fn tree(root: &Path) -> Vec<String> {
        let mut all: Vec<String> = walkdir::WalkDir::new(root)
            .into_iter()
            .flatten()
            .filter(|e| e.file_type().is_file())
            .map(|e| {
                e.path()
                    .strip_prefix(root)
                    .unwrap()
                    .to_string_lossy()
                    .replace('\\', "/")
            })
            .collect();
        all.sort();
        all
    }

    #[actix_web::test]
    async fn organizing_moves_what_was_approved_and_can_be_undone() {
        let t = Temp::new();
        let (lib, id) = library(&t).await;
        let root = t.0.join("comics");
        std::fs::create_dir_all(root.join("new stuff/old")).unwrap();
        write_cbz(&root.join("new stuff/Saga 001 (2012).cbz"), 3, None);
        // The same issue a second time, with fewer pages
        write_cbz(&root.join("new stuff/old/Saga_001_(2012).cbr"), 2, None);
        write_cbz(&root.join("Saga 002 (2012).cbz"), 2, None);
        std::fs::write(root.join("new stuff/notes.txt"), b"keep").unwrap();
        lib.scan(id).await.unwrap();
        let before = tree(&root);
        assert!(
            lib.organize_plan(id).await.unwrap().1.is_empty(),
            "no one knows which Saga this is"
        );
        lib.db
            .write(|c| c.execute("UPDATE runs SET year = 2012", []))
            .await
            .unwrap();
        let (_, mut moves) = lib.organize_plan(id).await.unwrap();
        assert_eq!(moves.len(), 3, "{moves:?}");
        // One wasn't approved, and one was tampered with
        let left = moves.iter().position(|m| m.from.contains("002")).unwrap();
        moves.remove(left);
        let mut wrong = moves[0].clone();
        wrong.to = t.0.join("elsewhere.cbz").to_string_lossy().into_owned();
        moves.push(wrong);
        let done = lib.organize(id, moves).await.unwrap();
        assert_eq!(done["moved"], 2, "{done}");
        assert_eq!(done["problems"].as_array().unwrap().len(), 1);
        assert_eq!(
            tree(&root),
            [
                "Other/Saga (2012)/Saga (2012) #001 (2).cbz",
                "Other/Saga (2012)/Saga (2012) #001.cbz",
                "Saga 002 (2012).cbz",
                "new stuff/notes.txt"
            ]
        );
        assert!(!root.join("new stuff/old").exists(), "left empty");
        // In order now, and a scan has nothing to learn
        assert_eq!(lib.organize_plan(id).await.unwrap().1.len(), 1);
        lib.scan(id).await.unwrap();
        assert_eq!(lib.scan_progress().total, 0);

        let batch = done["batch"].as_str().unwrap().to_string();
        let back = lib.undo(batch.clone()).await.unwrap();
        assert_eq!(back["undone"], 2, "{back}");
        assert_eq!(tree(&root), before);
        assert!(lib.undo(batch).await.is_err());
    }
}
