//! Settings, kept in `config.toml` in the config directory.

pub mod models;

use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use models::AppConfig;
use tracing::{info, warn};

use crate::auth::session::SessionKey;

pub type SharedConfig = Arc<RwLock<AppConfig>>;

pub fn config_path() -> PathBuf {
    crate::util::paths::config_dir().join("config.toml")
}

/// Load config from disk, or return default if not found.
fn load_config() -> AppConfig {
    let path = config_path();
    let contents = match std::fs::read_to_string(&path) {
        Ok(c) => c,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            info!("No config found at {}, using defaults", path.display());
            return AppConfig::default();
        }
        Err(e) => {
            warn!("Failed to read config at {}: {e}", path.display());
            return AppConfig::default();
        }
    };
    match toml::from_str(&contents) {
        Ok(config) => config,
        Err(e) => {
            warn!("Failed to parse config at {}: {e}", path.display());
            // Keep the unreadable file: starting from defaults would
            // otherwise save over it, losing its settings.
            let stamp = chrono::Utc::now().format("%Y%m%d%H%M%S");
            let backup = path.with_extension(format!("toml.unreadable-{stamp}"));
            match std::fs::copy(&path, &backup) {
                Ok(_) => warn!("Kept a copy of it at {}", backup.display()),
                Err(e) => warn!("Could not copy the unreadable config: {e}"),
            }
            AppConfig::default()
        }
    }
}

/// Save config to disk. Skipped during tests to avoid touching the real one.
pub fn save_config(config: &AppConfig) -> color_eyre::eyre::Result<()> {
    if cfg!(test) {
        return Ok(());
    }
    let path = config_path();
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let contents = toml::to_string_pretty(config)?;
    // Write a sibling file and rename it over the config, so a crash or a
    // full disk mid-write can never leave a half-written config.toml.
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, contents)?;
    std::fs::rename(&tmp, &path)?;
    info!("Saved config to {}", path.display());
    Ok(())
}

/// Load the config, filling in what a new install needs: the key that signs
/// sessions, and folders for downloads.
pub fn init_shared_config() -> SharedConfig {
    let mut config = load_config();
    let mut changed = false;
    if SessionKey::from_hex(&config.security.session_secret).is_none() {
        info!("Generating the session signing key");
        config.security.session_secret = SessionKey::generate_hex();
        changed = true;
    }
    let downloads = crate::util::paths::config_dir().join("downloads");
    for (dir, name) in [
        (&mut config.usenet.incomplete_dir, "incomplete"),
        (&mut config.usenet.complete_dir, "complete"),
    ] {
        if dir.is_empty() {
            *dir = downloads.join(name).to_string_lossy().into_owned();
            changed = true;
        }
    }
    if changed && let Err(e) = save_config(&config) {
        warn!("Failed to save config: {e}");
    }
    Arc::new(RwLock::new(config))
}
