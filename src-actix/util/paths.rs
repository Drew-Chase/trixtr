//! Where Trixtr keeps its settings, database and logs.

use std::path::PathBuf;

/// `TRIXTR_CONFIG_DIR` when set, else `trixtr` in the user's config directory
/// (`%APPDATA%\trixtr` on Windows, `~/.config/trixtr` on Linux).
pub fn config_dir() -> PathBuf {
    match std::env::var_os("TRIXTR_CONFIG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => dirs::config_dir()
            .unwrap_or_else(|| PathBuf::from("."))
            .join("trixtr"),
    }
}
