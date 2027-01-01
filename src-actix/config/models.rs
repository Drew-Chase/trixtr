//! What `config.toml` holds. The downloader and indexer settings are copied
//! from Playarr; a fix in one project must be carried to the other.

use serde::{Deserialize, Serialize};

fn default_true() -> bool {
    true
}

fn generate_client_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub security: SecurityConfig,
    #[serde(default)]
    pub library: LibraryConfig,
    #[serde(default)]
    pub metadata: MetadataConfig,
    #[serde(default)]
    pub reader: ReaderConfig,
    #[serde(default)]
    pub follow: FollowConfig,
    #[serde(default)]
    pub usenet: UsenetConfig,
    #[serde(default)]
    pub indexers: Vec<IndexerConfig>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SecurityConfig {
    /// Signs session cookies. Made once per install.
    #[serde(default)]
    pub session_secret: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LibraryConfig {
    /// Hours between scans of every folder; 0 scans only when asked.
    #[serde(default = "default_scan_hours")]
    pub scan_hours: u32,
    /// The library new downloads are filed in; the first one when unset.
    #[serde(default)]
    pub download_library: Option<i64>,
    /// Most megabytes of page images and covers kept on disk.
    #[serde(default = "default_cache_mb")]
    pub cache_mb: u64,
}

impl Default for LibraryConfig {
    fn default() -> Self {
        Self {
            scan_hours: default_scan_hours(),
            download_library: None,
            cache_mb: default_cache_mb(),
        }
    }
}

fn default_scan_hours() -> u32 {
    12
}
fn default_cache_mb() -> u64 {
    4096
}

/// Comic Vine and Metron. The key and the password are secrets.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MetadataConfig {
    #[serde(default)]
    pub comicvine_key: String,
    #[serde(default)]
    pub metron_username: String,
    #[serde(default)]
    pub metron_password: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ReaderConfig {
    /// Find the panels of the whole library ahead of time.
    #[serde(default = "default_true")]
    pub prepare: bool,
}

impl Default for ReaderConfig {
    fn default() -> Self {
        Self { prepare: true }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FollowConfig {
    /// Minutes between looks at the indexers' newest releases.
    #[serde(default = "default_feed_minutes")]
    pub feed_minutes: u32,
    /// Most searches a day for missing issues.
    #[serde(default = "default_daily_searches")]
    pub daily_searches: u32,
    /// A release scoring at least this is downloaded without asking.
    #[serde(default = "default_auto_score")]
    pub auto_score: i64,
}

impl Default for FollowConfig {
    fn default() -> Self {
        Self {
            feed_minutes: default_feed_minutes(),
            daily_searches: default_daily_searches(),
            auto_score: default_auto_score(),
        }
    }
}

fn default_feed_minutes() -> u32 {
    15
}
fn default_daily_searches() -> u32 {
    60
}
fn default_auto_score() -> i64 {
    80
}

/// A Newznab indexer. The API key is a secret.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct IndexerConfig {
    #[serde(default = "generate_client_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub url: String,
    #[serde(default = "default_api_path")]
    pub api_path: String,
    #[serde(default)]
    pub api_key: String,
    /// Newznab categories searched when a search names none.
    #[serde(default = "default_categories")]
    pub categories: Vec<u32>,
    /// 1 is searched and preferred first; ties keep list order.
    #[serde(default = "default_indexer_priority")]
    pub priority: u32,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default = "default_true")]
    pub enable_rss: bool,
    /// Used by searches started from the search page.
    #[serde(default = "default_true")]
    pub enable_interactive: bool,
    /// Used by searches Trixtr starts on its own.
    #[serde(default = "default_true")]
    pub enable_automatic: bool,
    /// Requests per day (UTC); none means unlimited.
    #[serde(default)]
    pub api_limit: Option<u32>,
    /// NZB downloads per day (UTC); none means unlimited.
    #[serde(default)]
    pub grab_limit: Option<u32>,
    #[serde(default = "default_indexer_timeout")]
    pub timeout_secs: u32,
}

impl Default for IndexerConfig {
    fn default() -> Self {
        Self {
            id: generate_client_id(),
            name: String::new(),
            url: String::new(),
            api_path: default_api_path(),
            api_key: String::new(),
            categories: default_categories(),
            priority: default_indexer_priority(),
            enabled: true,
            enable_rss: true,
            enable_interactive: true,
            enable_automatic: true,
            api_limit: None,
            grab_limit: None,
            timeout_secs: default_indexer_timeout(),
        }
    }
}

/// Books > Comics.
fn default_categories() -> Vec<u32> {
    vec![7030]
}
fn default_api_path() -> String {
    "/api".into()
}
fn default_indexer_priority() -> u32 {
    25
}
fn default_indexer_timeout() -> u32 {
    30
}

/// The built-in Usenet downloader: news servers, categories, folders and
/// post-processing. Passwords and the API key are secrets.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsenetConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default)]
    pub servers: Vec<NewsServerConfig>,
    #[serde(default)]
    pub categories: Vec<UsenetCategory>,
    /// Where jobs download to before post-processing.
    #[serde(default)]
    pub incomplete_dir: String,
    /// Where finished jobs go (in a category folder when the category has one).
    #[serde(default)]
    pub complete_dir: String,
    /// NZB files dropped here are added to the queue and the file removed.
    #[serde(default)]
    pub watch_dir: String,
    /// Decoded articles waiting to be written, in MiB.
    #[serde(default = "default_article_cache_mb")]
    pub article_cache_mb: u64,
    /// Downloading waits while a download folder has less free space than this.
    #[serde(default = "default_min_free_gb")]
    pub min_free_gb: u32,
    /// Octal permissions of finished folders, such as `775`; files get the same
    /// without the execute bits. Empty: leave them as they are. Not on Windows.
    #[serde(default)]
    pub permissions: String,
    /// The line's speed in MB/s, for limits in percent. 0: not known.
    #[serde(default)]
    pub line_speed: f64,
    /// The speed limit until the schedule changes it.
    #[serde(default)]
    pub speed_limit: SpeedLimit,
    #[serde(default)]
    pub schedule: Vec<ScheduleEntry>,
    #[serde(default)]
    pub post: PostProcessingConfig,
}

impl Default for UsenetConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            servers: Vec::new(),
            categories: Vec::new(),
            incomplete_dir: String::new(),
            complete_dir: String::new(),
            watch_dir: String::new(),
            article_cache_mb: default_article_cache_mb(),
            min_free_gb: default_min_free_gb(),
            permissions: String::new(),
            line_speed: 0.0,
            speed_limit: SpeedLimit::default(),
            schedule: Vec::new(),
            post: PostProcessingConfig::default(),
        }
    }
}

fn default_min_free_gb() -> u32 {
    1
}

fn default_article_cache_mb() -> u64 {
    128
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NewsServerConfig {
    /// Stable id, so a saved password survives renaming the server.
    #[serde(default = "generate_client_id")]
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub host: String,
    #[serde(default = "default_nntp_port")]
    pub port: u16,
    #[serde(default = "default_true")]
    pub tls: bool,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "default_connections")]
    pub connections: u32,
    /// 0 is the primary; higher numbers are fill servers, asked only for
    /// articles the servers before them don't have.
    #[serde(default)]
    pub priority: u32,
    /// Days of retention; 0 means unknown/unlimited.
    #[serde(default)]
    pub retention_days: u32,
    /// Optional servers are skipped while they are down; required servers are
    /// waited for.
    #[serde(default)]
    pub optional: bool,
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// Commands sent before reading the first reply (1 turns pipelining off).
    #[serde(default = "default_pipeline")]
    pub pipelining: u32,
    /// Stop using the server after this many GB per period; 0: no quota.
    #[serde(default)]
    pub quota_gb: u32,
    #[serde(default)]
    pub quota_period: QuotaPeriod,
    /// Day a week (1 is Monday) or month starts over.
    #[serde(default = "default_reset_day")]
    pub quota_reset_day: u32,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum QuotaPeriod {
    Day,
    Week,
    #[default]
    Month,
    /// A block of data that never starts over.
    Total,
}

fn default_reset_day() -> u32 {
    1
}

/// A download speed limit; 0 means none.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Default)]
pub struct SpeedLimit {
    pub value: f64,
    #[serde(default)]
    pub unit: LimitUnit,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum LimitUnit {
    /// MB per second.
    #[default]
    Mbs,
    /// Of the line's speed.
    Percent,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ScheduleAction {
    Pause,
    Resume,
    Limit,
}

/// Something the downloader does at a set time.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ScheduleEntry {
    #[serde(default = "default_true")]
    pub enabled: bool,
    /// 1 (Monday) to 7; empty means every day.
    #[serde(default)]
    pub days: Vec<u8>,
    /// "HH:MM", in the server's time zone.
    pub time: String,
    pub action: ScheduleAction,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limit: Option<SpeedLimit>,
}

fn default_nntp_port() -> u16 {
    563
}
fn default_connections() -> u32 {
    8
}
fn default_pipeline() -> u32 {
    2
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Default)]
#[serde(rename_all = "lowercase")]
pub enum UsenetPriority {
    Low,
    #[default]
    Normal,
    High,
    Force,
}

impl UsenetPriority {
    /// SABnzbd's numbers: -1 low, 0 normal, 1 high, 2 force.
    pub fn sab_value(self) -> i64 {
        match self {
            Self::Low => -1,
            Self::Normal => 0,
            Self::High => 1,
            Self::Force => 2,
        }
    }

    pub fn from_sab(value: i64) -> Option<Self> {
        match value {
            -1 => Some(Self::Low),
            0 => Some(Self::Normal),
            1 => Some(Self::High),
            2 => Some(Self::Force),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Normal => "Normal",
            Self::High => "High",
            Self::Force => "Force",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UsenetCategory {
    pub name: String,
    #[serde(default)]
    pub priority: UsenetPriority,
    /// Folder under `complete_dir`, or an absolute path. Empty: the category name.
    #[serde(default)]
    pub folder: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PostProcessingConfig {
    /// `par2` (par2cmdline or par2cmdline-turbo) used to repair. Empty: look on PATH.
    #[serde(default)]
    pub par2_path: String,
    /// `7z`, for 7z archives and whatever the built-in RAR and ZIP readers
    /// can't open. Empty: look on PATH.
    #[serde(default)]
    pub sevenzip_path: String,
    /// `unrar`, for RAR files the built-in reader can't open. Empty: look on PATH.
    #[serde(default)]
    pub unrar_path: String,
    /// Passwords tried, in order, on encrypted archives.
    #[serde(default)]
    pub passwords: Vec<String>,
    #[serde(default = "default_true")]
    pub unpack: bool,
    /// Extract an archive set as soon as all of its volumes are downloaded.
    #[serde(default = "default_true")]
    pub direct_unpack: bool,
    /// Delete archives and par2 files after a successful unpack.
    #[serde(default = "default_true")]
    pub delete_archives: bool,
    /// Fail a job early when more articles are missing than par2 can repair.
    #[serde(default = "default_true")]
    pub abort_unrecoverable: bool,
    /// Check that a sample of articles exists before downloading a job.
    #[serde(default = "default_true")]
    pub check_availability: bool,
    /// Keep the files of failed jobs (otherwise they are deleted).
    #[serde(default)]
    pub keep_failed_files: bool,
    /// Name a job's main file after the job when its own name is random.
    #[serde(default = "default_true")]
    pub deobfuscate: bool,
    /// Delete sample videos.
    #[serde(default)]
    pub remove_samples: bool,
    /// File extensions that don't belong in a download, without the dot.
    #[serde(default = "default_unwanted_extensions")]
    pub unwanted_extensions: Vec<String>,
    #[serde(default)]
    pub unwanted_action: UnwantedAction,
    /// Fail a job as soon as its archive turns out to be encrypted and no
    /// password is known.
    #[serde(default = "default_true")]
    pub abort_encrypted: bool,
}

/// What happens to a job with unwanted files in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum UnwantedAction {
    /// The job fails, so Trixtr looks for another release.
    #[default]
    Fail,
    Delete,
    Off,
}

fn default_unwanted_extensions() -> Vec<String> {
    [
        "exe", "com", "scr", "pif", "lnk", "bat", "cmd", "vbs", "vbe", "js", "jse", "wsf", "hta",
        "ps1", "msi", "dll", "jar", "apk", "dmg",
    ]
    .map(str::to_string)
    .to_vec()
}

impl Default for PostProcessingConfig {
    fn default() -> Self {
        Self {
            par2_path: String::new(),
            sevenzip_path: String::new(),
            unrar_path: String::new(),
            passwords: Vec::new(),
            unpack: true,
            direct_unpack: true,
            delete_archives: true,
            abort_unrecoverable: true,
            check_availability: true,
            keep_failed_files: false,
            deobfuscate: true,
            remove_samples: false,
            unwanted_extensions: default_unwanted_extensions(),
            unwanted_action: UnwantedAction::default(),
            abort_encrypted: true,
        }
    }
}
