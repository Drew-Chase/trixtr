//! New versions of Trixtr: `/api/updates`.
//!
//! Trixtr looks at its releases on GitHub a few times a day. Where it may, it
//! downloads a new one, checks it against the release's checksums, and starts
//! it in its own place. Elsewhere, as in a container, it says how to update.

mod install;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use actix_web::{HttpRequest, HttpResponse, get, post, web};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::Notify;
use tracing::{debug, error, info};

use crate::config::SharedConfig;
use crate::db::Db;
use crate::http_error::{Error, Result};
use crate::library::Library;
use crate::users::{self, Permission};

pub const CURRENT: &str = env!("CARGO_PKG_VERSION");
/// Set while building to try updates against another server. It can't be
/// changed in a finished program.
const SOURCE: Option<&str> = option_env!("TRIXTR_TEST_RELEASES");
const RELEASES: &str = "https://api.github.com/repos/Drew-Chase/trixtr/releases?per_page=100";
const DOWNLOADS: &str = "https://github.com/Drew-Chase/trixtr/releases/download/";
const CHECKSUMS: &str = "SHA256SUMS.txt";
const CHECK_EVERY: Duration = Duration::from_secs(6 * 3600);
/// The changelog asks again when what is known is older than this.
const FRESH: i64 = 10 * 60;
/// An update installs itself once nobody has been around for this long.
const QUIET: i64 = 30 * 60;

/* Restarting ─────────────────────────────────────────────────────────────── */

static RESTART: AtomicBool = AtomicBool::new(false);
static STOP: LazyLock<Notify> = LazyLock::new(Notify::new);
/// Started in place of the program itself, where there is one.
static INSTALLER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// Where the program is, read before an update replaces it: on Linux the path
/// of a replaced one ends in " (deleted)".
static PROGRAM: LazyLock<Option<PathBuf>> = LazyLock::new(|| std::env::current_exe().ok());

/// Remember where the program is. Called first thing.
pub fn init() {
    LazyLock::force(&PROGRAM);
}

/// Resolves when Trixtr should stop, to start again as another version.
pub async fn stopped() {
    STOP.notified().await;
}

pub fn restart_requested() -> bool {
    RESTART.load(Ordering::Acquire)
}

/// Start the new version. Only returns when that fails.
pub fn restart() -> std::io::Error {
    let Some(program) = PROGRAM.as_ref() else {
        return std::io::Error::other("the program's path is not known");
    };
    let installer = INSTALLER.lock().unwrap_or_else(|e| e.into_inner()).take();
    if let Some(installer) = installer {
        match install::run_msi(&installer, program) {
            Ok(()) => std::process::exit(0),
            Err(e) => error!("The installer didn't start: {e}"),
        }
    }
    install::start_again(program)
}

/* Releases ───────────────────────────────────────────────────────────────── */

#[derive(Clone, Debug, Deserialize)]
struct Asset {
    name: String,
    #[serde(default)]
    size: u64,
    browser_download_url: String,
}

#[derive(Debug, Deserialize)]
struct GithubRelease {
    tag_name: String,
    body: Option<String>,
    #[serde(default)]
    html_url: String,
    published_at: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
    #[serde(default)]
    assets: Vec<Asset>,
}

#[derive(Clone, Debug, Serialize)]
struct Release {
    version: Version,
    /// Markdown; empty until someone wrote it.
    notes: String,
    url: String,
    published_at: Option<String>,
    preview: bool,
    #[serde(skip)]
    assets: Vec<Asset>,
}

/// Every version that is out, newest first.
fn published(releases: Vec<GithubRelease>) -> Vec<Release> {
    let mut list: Vec<Release> = releases
        .into_iter()
        .filter(|r| !r.draft)
        .filter_map(|r| {
            Some(Release {
                version: Version::parse(r.tag_name.trim_start_matches('v')).ok()?,
                notes: r.body.unwrap_or_default().trim().to_string(),
                url: Some(r.html_url)
                    .filter(|u| u.starts_with("https://github.com/"))
                    .unwrap_or_default(),
                published_at: r.published_at,
                preview: r.prerelease,
                assets: r.assets,
            })
        })
        .collect();
    list.sort_by(|a, b| b.version.cmp(&a.version));
    list
}

/// The newest version after this one, leaving previews out.
fn newer<'a>(releases: &'a [Release], current: &str) -> Option<&'a Release> {
    let current = Version::parse(current).ok()?;
    releases
        .iter()
        .find(|r| !r.preview && r.version.pre.is_empty())
        .filter(|r| r.version > current)
}

/// `name`'s checksum in a `SHA256SUMS.txt`.
fn checksum_of<'a>(sums: &'a str, name: &str) -> Option<&'a str> {
    sums.lines().find_map(|line| {
        let (sum, file) = line.split_once(char::is_whitespace)?;
        (file.trim().trim_start_matches('*') == name && sum.len() == 64).then_some(sum)
    })
}

/* How this copy was installed ────────────────────────────────────────────── */

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
enum Kind {
    /// A program in a folder of someone's choice, or put there by installer.sh.
    Portable,
    /// By setup.exe. Updated like a portable one.
    Setup,
    /// By the .msi. Windows keeps track of its files, so it has to update them.
    Msi,
    Container,
    /// Built here, so a download would replace someone's own work.
    Source,
    /// There are no downloads for this kind of computer.
    Platform,
    /// Trixtr may not write where it is.
    Permission,
}

impl Kind {
    fn can_install(self) -> bool {
        matches!(self, Self::Portable | Self::Setup | Self::Msi)
    }

    fn asset(self, version: &Version) -> String {
        let system = if cfg!(windows) { "windows" } else { "linux" };
        let ending = match self {
            Self::Msi => "setup.msi",
            _ if cfg!(windows) => "portable.zip",
            _ => "portable.tar.gz",
        };
        format!(
            "trixtr-v{version}-{system}-{}-{ending}",
            std::env::consts::ARCH
        )
    }
}

fn in_container() -> bool {
    std::env::var_os("TRIXTR_CONTAINER").is_some()
        || std::env::var_os("KUBERNETES_SERVICE_HOST").is_some()
        || Path::new("/.dockerenv").exists()
        || Path::new("/run/.containerenv").exists()
}

fn has_downloads() -> bool {
    cfg!(any(
        all(windows, target_arch = "x86_64"),
        all(
            target_os = "linux",
            target_env = "gnu",
            any(target_arch = "x86_64", target_arch = "aarch64")
        )
    ))
}

fn can_write_in(dir: &Path) -> bool {
    let probe = dir.join(format!(".trixtr-{}", uuid::Uuid::new_v4().simple()));
    let ok = std::fs::write(&probe, b"").is_ok();
    let _ = std::fs::remove_file(&probe);
    ok
}

/// What the installers wrote down, if it is about the copy in this folder.
#[cfg(windows)]
fn installed_by(dir: &Path) -> Option<Kind> {
    let key = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey("Software\\Trixtr")
        .ok()?;
    let path: String = key.get_value("InstallPath").ok()?;
    let here = |p: &Path| std::fs::canonicalize(p).ok();
    if here(Path::new(&path))? != here(dir)? {
        return None;
    }
    match key.get_value::<String, _>("InstalledBy").ok()?.as_str() {
        "setup" => Some(Kind::Setup),
        "msi" => Some(Kind::Msi),
        _ => None,
    }
}

#[cfg(not(windows))]
fn installed_by(_: &Path) -> Option<Kind> {
    None
}

/// Windows' list of apps shows the version setup.exe wrote there.
fn note_version(version: &Version) {
    #[cfg(windows)]
    {
        let noted = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey_with_flags(
                "Software\\Microsoft\\Windows\\CurrentVersion\\Uninstall\\Trixtr",
                winreg::enums::KEY_SET_VALUE,
            )
            .and_then(|key| key.set_value("DisplayVersion", &version.to_string()));
        if let Err(e) = noted {
            debug!("The new version isn't in Windows' list of apps: {e}");
        }
    }
    #[cfg(not(windows))]
    let _ = version;
}

/// Looks at the disk: not for the async threads.
fn kind() -> Kind {
    if in_container() {
        return Kind::Container;
    }
    let Some(dir) = PROGRAM.as_deref().and_then(Path::parent) else {
        return Kind::Permission;
    };
    if crate::DEBUG || dir.join(".cargo-lock").exists() {
        return Kind::Source;
    }
    if !has_downloads() {
        return Kind::Platform;
    }
    match installed_by(dir) {
        Some(Kind::Msi) => Kind::Msi,
        _ if !can_write_in(dir) => Kind::Permission,
        other => other.unwrap_or(Kind::Portable),
    }
}

/* State ──────────────────────────────────────────────────────────────────── */

/// How far an installation is.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(tag = "step", rename_all = "lowercase")]
enum Progress {
    #[default]
    Idle,
    Downloading {
        received: u64,
        total: u64,
    },
    Installing,
    /// Comics are being moved or scanned; that is finished first.
    Waiting,
    Restarting,
    Failed {
        error: String,
    },
}

impl Progress {
    fn busy(&self) -> bool {
        !matches!(self, Self::Idle | Self::Failed { .. })
    }
}

#[derive(Default)]
struct State {
    releases: Vec<Release>,
    checked_at: Option<i64>,
    error: Option<String>,
    progress: Progress,
}

fn now() -> i64 {
    chrono::Utc::now().timestamp()
}

fn problem(e: impl std::fmt::Display) -> Error {
    Error::UpstreamError(e.to_string())
}

/// What went wrong, without the kind of error it is.
fn plain(e: &Error) -> String {
    let text = e.to_string();
    match e {
        Error::UpstreamError(why) | Error::BadRequest(why) => why.clone(),
        _ => text,
    }
}

#[derive(Clone)]
pub struct Updates {
    http: reqwest::Client,
    source: String,
    /// Where downloads have to come from.
    downloads: String,
    config: SharedConfig,
    db: Db,
    library: Library,
    /// For the .msi, which has to outlive this program.
    folder: PathBuf,
    state: Arc<Mutex<State>>,
    checking: Arc<tokio::sync::Mutex<()>>,
}

impl Updates {
    pub fn new(config: SharedConfig, db: Db, library: Library, folder: PathBuf) -> Self {
        let source = SOURCE.unwrap_or(RELEASES).to_string();
        let downloads = match SOURCE {
            // Everything from the same test server
            Some(url) => url[..url.rfind('/').map_or(0, |i| i + 1)].to_string(),
            None => DOWNLOADS.to_string(),
        };
        Self {
            http: reqwest::Client::builder()
                .user_agent(concat!("trixtr/", env!("CARGO_PKG_VERSION")))
                .connect_timeout(Duration::from_secs(15))
                .read_timeout(Duration::from_secs(30))
                .build()
                .unwrap_or_default(),
            source,
            downloads,
            config,
            db,
            library,
            folder,
            state: Arc::default(),
            checking: Arc::default(),
        }
    }

    fn with<T>(&self, f: impl FnOnce(&mut State) -> T) -> T {
        f(&mut self.state.lock().unwrap_or_else(|e| e.into_inner()))
    }

    fn step(&self, progress: Progress) {
        self.with(|s| s.progress = progress);
    }

    async fn fetch(&self) -> Result<Vec<Release>> {
        let response = self
            .http
            .get(&self.source)
            .header("Accept", "application/vnd.github+json")
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .map_err(|_| problem("GitHub can't be reached"))?;
        match response.status().as_u16() {
            200 => {}
            403 | 429 => {
                return Err(problem(
                    "GitHub answers only so many questions an hour. Try again later",
                ));
            }
            n => return Err(problem(format!("GitHub answered with status {n}"))),
        }
        let releases = response
            .json()
            .await
            .map_err(|_| problem("GitHub's answer makes no sense"))?;
        Ok(published(releases))
    }

    /// Ask what is out, unless that is known from less than `age` seconds ago.
    async fn check(&self, age: i64) -> Result<Option<Release>> {
        let _turn = self.checking.lock().await;
        if self.with(|s| s.checked_at.is_none_or(|at| now() - at >= age)) {
            let found = self.fetch().await;
            self.with(|s| {
                s.checked_at = Some(now());
                s.error = found.as_ref().err().map(plain);
                if let Ok(list) = &found {
                    s.releases = list.clone();
                }
            });
            found?;
        }
        Ok(self.with(|s| newer(&s.releases, CURRENT).cloned()))
    }

    /// Claim the installation, so that there is only one.
    fn begin(&self) -> Result<Release> {
        self.with(|s| {
            if s.progress.busy() {
                return Err(Error::Conflict("An update is being installed".into()));
            }
            let release = newer(&s.releases, CURRENT)
                .cloned()
                .ok_or_else(|| Error::BadRequest("Trixtr is up to date".into()))?;
            s.progress = Progress::Downloading {
                received: 0,
                total: 0,
            };
            Ok(release)
        })
    }

    /// Download a version, put it in this one's place and restart.
    async fn install(&self, release: Release, kind: Kind) -> Result<()> {
        if let Err(e) = self.replace(&release, kind).await {
            error!("Trixtr {} couldn't be installed: {e}", release.version);
            self.step(Progress::Failed { error: plain(&e) });
            return Err(e);
        }
        // Comics that are being moved or filed come first. A scan just starts
        // over, so it isn't waited for. Nothing new begins after this.
        let turn = loop {
            if let Ok(turn) = self.library.scanning.clone().try_lock_owned() {
                break Some(turn);
            }
            if self.library.scan_progress().running {
                break None;
            }
            self.step(Progress::Waiting);
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        std::mem::forget(turn);
        info!("Restarting as Trixtr {}", release.version);
        self.step(Progress::Restarting);
        // Long enough for the page to see it happen
        tokio::time::sleep(Duration::from_secs(2)).await;
        RESTART.store(true, Ordering::Release);
        STOP.notify_one();
        Ok(())
    }

    async fn replace(&self, release: &Release, kind: Kind) -> Result<()> {
        let program = PROGRAM
            .clone()
            .ok_or_else(|| problem("The program's path is not known"))?;
        let bytes = self
            .download(release, &kind.asset(&release.version))
            .await?;
        self.step(Progress::Installing);
        let (version, folder) = (release.version.clone(), self.folder.clone());
        tokio::task::spawn_blocking(move || {
            if kind == Kind::Msi {
                std::fs::create_dir_all(&folder)?;
                let installer = folder.join(format!("trixtr-{version}.msi"));
                std::fs::write(&installer, bytes)?;
                *INSTALLER.lock().unwrap_or_else(|e| e.into_inner()) = Some(installer);
                return Ok(());
            }
            let files = install::unpack(&bytes, cfg!(windows))?;
            install::put_in_place(&program, &files, &version.to_string())?;
            if kind == Kind::Setup {
                note_version(&version);
            }
            Ok(())
        })
        .await
        .map_err(problem)?
        .map_err(|e: std::io::Error| problem(format!("The new version can't be installed: {e}")))
    }

    /// A file of a release, checked against the release's checksums.
    async fn download(&self, release: &Release, name: &str) -> Result<Vec<u8>> {
        let find = |name: &str| {
            release
                .assets
                .iter()
                .find(|a| a.name == name && a.browser_download_url.starts_with(&self.downloads))
                .ok_or_else(|| problem(format!("Trixtr {} has no {name}", release.version)))
        };
        let (file, sums) = (find(name)?, find(CHECKSUMS)?);
        let failed = |_| problem("The checksums can't be downloaded");
        let sums = self
            .http
            .get(&sums.browser_download_url)
            .timeout(Duration::from_secs(30))
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(failed)?
            .text()
            .await
            .map_err(failed)?;
        let expected = checksum_of(&sums, name)
            .ok_or_else(|| problem(format!("There is no checksum for {name}")))?
            .to_lowercase();

        let failed = |_| problem("The download failed");
        let mut response = self
            .http
            .get(&file.browser_download_url)
            .send()
            .await
            .and_then(|r| r.error_for_status())
            .map_err(failed)?;
        let total = response.content_length().unwrap_or(file.size);
        let (mut bytes, mut hash) = (Vec::new(), Sha256::new());
        while let Some(chunk) = response.chunk().await.map_err(failed)? {
            if (bytes.len() + chunk.len()) as u64 > install::MAX_SIZE {
                return Err(problem("The download is far larger than a release"));
            }
            hash.update(&chunk);
            bytes.extend_from_slice(&chunk);
            self.step(Progress::Downloading {
                received: bytes.len() as u64,
                total,
            });
        }
        let actual: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
        if actual != expected {
            return Err(problem("The download is damaged. Try again"));
        }
        Ok(bytes)
    }

    /// Whether nobody is reading and nothing is downloading.
    async fn is_quiet(&self) -> Result<bool> {
        self.db
            .read(|c| {
                c.query_row(
                    "SELECT COALESCE((SELECT MAX(last_seen) FROM users), 0) < ?1
                       AND NOT EXISTS (SELECT 1 FROM usenet_jobs WHERE status IN ('checking', 'downloading', 'verifying', 'repairing', 'unpacking', 'moving'))",
                    [now() - QUIET],
                    |r| r.get(0),
                )
            })
            .await
    }

    /// Look for new versions for as long as Trixtr runs.
    pub async fn run(self) {
        let task = crate::tasks::register(
            "updates",
            "New versions",
            "Looks whether there is a new version of Trixtr",
            true,
        );
        task.wait(Duration::from_secs(20)).await;
        // By now the version that was replaced has ended
        let folder = self.folder.clone();
        let _ = tokio::task::spawn_blocking(move || {
            if let Some(program) = PROGRAM.as_ref() {
                install::clean_up(program);
            }
            let _ = std::fs::remove_dir_all(folder);
        })
        .await;
        let mut told = None;
        loop {
            let settings = self
                .config
                .read()
                .map(|c| c.updates.clone())
                .unwrap_or_default();
            task.set_off(!settings.check);
            if !settings.check {
                task.set_next(None);
                task.wait(CHECK_EVERY).await;
                continue;
            }
            let found = {
                let mut run = task.start();
                let found = self.check(FRESH).await;
                if let Err(e) = &found {
                    debug!("No look at new versions: {e}");
                    run.fail(plain(e));
                }
                found.ok().flatten()
            };
            let mut next = CHECK_EVERY;
            if let Some(release) = found {
                if told.as_ref() != Some(&release.version) {
                    task.note(format!("Trixtr {} is out", release.version));
                    told = Some(release.version.clone());
                }
                let kind = tokio::task::spawn_blocking(kind)
                    .await
                    .unwrap_or(Kind::Permission);
                if settings.install && kind.can_install() {
                    if !self.is_quiet().await.unwrap_or(false) {
                        next = Duration::from_secs(10 * 60);
                    } else if let Ok(release) = self.begin()
                        && let Err(e) = self.install(release, kind).await
                    {
                        task.note(format!("It wasn't installed: {}", plain(&e)));
                    }
                }
            }
            task.wait(next).await;
        }
    }

    async fn view(&self) -> Result<Value> {
        let kind = tokio::task::spawn_blocking(kind)
            .await
            .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
        let settings = self
            .config
            .read()
            .map_err(|e| color_eyre::eyre::eyre!("{e}"))?
            .updates
            .clone();
        Ok(self.with(|s| {
            json!({
                "current": CURRENT,
                "update": newer(&s.releases, CURRENT).map(|r| &r.version),
                "checked_at": s.checked_at,
                "error": s.error,
                "progress": s.progress,
                "kind": kind,
                "can_install": kind.can_install(),
                "windows": cfg!(windows),
                "settings": settings,
            })
        }))
    }
}

/* Endpoints ──────────────────────────────────────────────────────────────── */

#[get("/updates")]
async fn view(req: HttpRequest, updates: web::Data<Updates>) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    Ok(HttpResponse::Ok().json(updates.view().await?))
}

/// Every version with what changed in it, for anyone signed in.
#[get("/updates/changelog")]
async fn changelog(req: HttpRequest, updates: web::Data<Updates>) -> Result<HttpResponse> {
    users::current(&req)?;
    let checked = updates.check(FRESH).await;
    let releases = updates.with(|s| s.releases.clone());
    if releases.is_empty() {
        checked?;
    }
    Ok(HttpResponse::Ok().json(json!({ "current": CURRENT, "releases": releases })))
}

#[post("/updates/check")]
async fn check(req: HttpRequest, updates: web::Data<Updates>) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    updates.check(0).await?;
    Ok(HttpResponse::Ok().json(updates.view().await?))
}

#[post("/updates/install")]
async fn start(req: HttpRequest, updates: web::Data<Updates>) -> Result<HttpResponse> {
    users::require(&req, Permission::SettingsManage).await?;
    let kind = tokio::task::spawn_blocking(kind)
        .await
        .map_err(|e| color_eyre::eyre::eyre!("{e}"))?;
    if !kind.can_install() {
        return Err(Error::BadRequest("This copy can't update itself".into()));
    }
    let release = updates.begin()?;
    info!("Installing Trixtr {}", release.version);
    let updates = updates.get_ref().clone();
    actix_web::rt::spawn(async move { updates.install(release, kind).await });
    Ok(HttpResponse::Accepted().json(json!({ "success": true })))
}

pub fn configure(cfg: &mut web::ServiceConfig) {
    cfg.service(view)
        .service(changelog)
        .service(check)
        .service(start);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::comics::archive::tests::Temp;
    use wiremock::matchers::path;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    fn release(tag: &str, preview: bool, assets: Vec<Asset>) -> Value {
        json!({
            "tag_name": tag, "body": null, "html_url": format!("https://github.com/x/{tag}"), "prerelease": preview,
            "assets": assets.iter().map(|a| json!({ "name": a.name, "browser_download_url": a.browser_download_url })).collect::<Vec<_>>(),
        })
    }

    async fn updates(t: &Temp, server: &MockServer) -> Updates {
        let (library, _) = crate::library::tests::library(t).await;
        let (config, db) = (library.config.clone(), library.db.clone());
        let mut updates = Updates::new(config, db, library, t.0.join("updates"));
        updates.source = format!("{}/releases", server.uri());
        updates.downloads = format!("{}/files/", server.uri());
        updates
    }

    #[test]
    fn only_finished_versions_after_this_one_are_offered() {
        let list: Vec<GithubRelease> = serde_json::from_value(json!([
            release("v1.9.0", false, vec![]),
            release("v1.11.0-beta.1", true, vec![]),
            release("v1.10.0", false, vec![]),
            release("nightly", false, vec![]),
            { "tag_name": "v9.0.0", "draft": true }
        ]))
        .unwrap();
        let list = published(list);
        let versions: Vec<_> = list.iter().map(|r| r.version.to_string()).collect();
        assert_eq!(versions, ["1.11.0-beta.1", "1.10.0", "1.9.0"]);
        let offered = |current| newer(&list, current).map(|r| r.version.to_string());
        assert_eq!(offered("1.9.0").as_deref(), Some("1.10.0"));
        assert_eq!(offered("1.10.0-beta.2").as_deref(), Some("1.10.0"));
        assert_eq!(offered("1.10.0"), None);
        assert_eq!(offered("2.0.0"), None);
    }

    #[actix_web::test]
    async fn downloads_are_checked_and_come_from_the_releases() {
        let (t, server) = (Temp::new(), MockServer::start().await);
        let good = Sha256::digest(b"program")
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>();
        let asset = |name: &str, from: &str| Asset {
            name: name.into(),
            size: 0,
            browser_download_url: format!("{}/{from}/{name}", server.uri()),
        };
        let assets = vec![
            asset("good", "files"),
            asset("bad", "files"),
            asset("unlisted", "files"),
            asset("elsewhere", "other"),
            asset(CHECKSUMS, "files"),
        ];
        let answer = |body: String| ResponseTemplate::new(200).set_body_string(body);
        for (name, body) in [
            ("/files/good", "program".to_string()),
            ("/files/bad", "something else".to_string()),
            ("/files/unlisted", "program".to_string()),
            ("/other/elsewhere", "program".to_string()),
            (
                "/files/SHA256SUMS.txt",
                format!("{good}  good\n{good} *bad\n{good}  elsewhere\n"),
            ),
        ] {
            Mock::given(path(name))
                .respond_with(answer(body))
                .mount(&server)
                .await;
        }
        Mock::given(path("/releases"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(json!([release("v99.0.0", false, assets)])),
            )
            .expect(1)
            .mount(&server)
            .await;
        let updates = updates(&t, &server).await;
        let found = updates.check(FRESH).await.unwrap().unwrap();
        // Known from a moment ago, so not asked for again
        updates.check(FRESH).await.unwrap();

        assert_eq!(updates.download(&found, "good").await.unwrap(), b"program");
        let why = async |name| {
            updates
                .download(&found, name)
                .await
                .unwrap_err()
                .to_string()
        };
        assert!(why("bad").await.contains("damaged"));
        assert!(why("unlisted").await.contains("no checksum"));
        assert!(why("elsewhere").await.contains("has no elsewhere"));
        assert!(why("missing").await.contains("has no missing"));

        updates.step(Progress::Idle);
        // Only one installation at a time
        assert!(updates.begin().is_ok());
        assert!(matches!(updates.begin(), Err(Error::Conflict(_))));
    }

    #[actix_web::test]
    async fn updates_wait_until_nobody_is_around() {
        let (t, server) = (Temp::new(), MockServer::start().await);
        let updates = updates(&t, &server).await;
        assert!(updates.is_quiet().await.unwrap());
        updates
            .db
            .write(|c| {
                c.execute(
                    "INSERT INTO users (name, password_hash, admin, last_seen, created_at) VALUES ('a', '', 1, ?1, 0)",
                    [now() - 60],
                )
            })
            .await
            .unwrap();
        assert!(!updates.is_quiet().await.unwrap());
    }
}
