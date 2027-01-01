//! Where the app keeps its files: the per-user directories of each platform,
//! under the app's identifier. They are the ones the Tauri build used, so an
//! upgrade finds its config, its cache and its logs where it left them.

use std::path::PathBuf;

/// The bundle identifier, on every platform.
pub const IDENTIFIER: &str = "com.exptech.trem-lite";

/// Under a directory of our own when `TREM_HOME` is set: a second copy, for
/// development, that shares nothing with the installed one.
fn under(base: Option<PathBuf>, kind: &str) -> Result<PathBuf, String> {
    if let Some(home) = std::env::var_os("TREM_HOME").filter(|v| !v.is_empty()) {
        return Ok(PathBuf::from(home).join(kind));
    }
    base.map(|dir| dir.join(IDENTIFIER))
        .ok_or_else(|| format!("no {kind} directory on this system"))
}

/// `config.yml`.
pub fn config() -> Result<PathBuf, String> {
    under(dirs::config_dir(), "config")
}

/// Logs, and the frames a file replay reads.
pub fn data() -> Result<PathBuf, String> {
    under(dirs::data_dir(), "data")
}

/// What only this machine needs: the intensity model, markers, the instance lock.
pub fn local() -> Result<PathBuf, String> {
    under(dirs::data_local_dir(), "local")
}

/// The HTTP cache and a downloaded update.
pub fn cache() -> Result<PathBuf, String> {
    under(dirs::cache_dir(), "cache")
}

/// Where tauri-plugin-log, used before src/logging, kept its files.
pub fn old_plugin_logs() -> Result<PathBuf, String> {
    if cfg!(target_os = "macos") {
        dirs::home_dir()
            .map(|home| home.join("Library/Logs").join(IDENTIFIER))
            .ok_or_else(|| "no home directory".into())
    } else {
        local().map(|dir| dir.join("logs"))
    }
}
