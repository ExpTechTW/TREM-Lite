//! The downloaded package on disk, from its download to the launch that
//! installs it.

use std::path::{Path, PathBuf};

use base64::Engine;
use tauri::{AppHandle, Manager};

pub fn staging_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_cache_dir()
        .map(|dir| dir.join("update"))
        .map_err(|e| e.to_string())
}

/// The version file is what marks a staged package complete, so it is removed
/// first when staging and written last: a crash mid-write leaves a package
/// with no version, which launch ignores.
pub fn staged_version(dir: &Path) -> Option<String> {
    std::fs::read_to_string(dir.join("version"))
        .ok()
        .filter(|v| !v.is_empty())
}

pub fn stage(dir: &Path, version: &str, bytes: &[u8]) -> Result<(), String> {
    let _ = std::fs::remove_file(dir.join("version"));
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("package"), bytes).map_err(|e| e.to_string())?;
    std::fs::write(dir.join("version"), version).map_err(|e| e.to_string())
}

/// Checks the signature again before a staged package is installed.
///
/// It was verified when it was downloaded, but it then sat on disk for as long
/// as the app kept running, and on Windows the MSI installs with elevation:
/// whoever can write the cache directory could otherwise have their own
/// installer run as administrator the moment the user accepts the prompt.
pub fn verify(app: &AppHandle, bytes: &[u8], signature: &str) -> Result<(), String> {
    let pubkey = app
        .config()
        .plugins
        .0
        .get("updater")
        .and_then(|updater| updater.get("pubkey"))
        .and_then(|key| key.as_str())
        .ok_or("no updater pubkey configured")?;
    verify_with(pubkey, bytes, signature)
}

/// The plugin's own check, repeated: both the key and the signature arrive as
/// base64 of minisign's text format.
fn verify_with(pubkey: &str, bytes: &[u8], signature: &str) -> Result<(), String> {
    let decode = |b64: &str| -> Result<String, String> {
        let raw = base64::engine::general_purpose::STANDARD
            .decode(b64)
            .map_err(|e| e.to_string())?;
        String::from_utf8(raw).map_err(|e| e.to_string())
    };
    let key = minisign_verify::PublicKey::decode(&decode(pubkey)?).map_err(|e| e.to_string())?;
    let sig = minisign_verify::Signature::decode(&decode(signature)?).map_err(|e| e.to_string())?;
    key.verify(bytes, &sig, true).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    //! `verify` against a real signed release asset: a staged package is only
    //! installed if this passes, so a mistake here blocks every update.
    fn check(bytes: &[u8], sig: &str) -> Result<(), String> {
        let conf: serde_json::Value =
            serde_json::from_str(include_str!("../../tauri.conf.json")).unwrap();
        let pubkey = conf["plugins"]["updater"]["pubkey"].as_str().unwrap();
        super::verify_with(pubkey, bytes, sig)
    }

    #[test]
    fn a_published_package_verifies_and_a_tampered_one_does_not() {
        let (Ok(pkg), Ok(sig)) = (
            std::env::var("TREM_TEST_PKG"),
            std::env::var("TREM_TEST_SIG"),
        ) else {
            eprintln!("skipped: set TREM_TEST_PKG and TREM_TEST_SIG");
            return;
        };
        let mut bytes = std::fs::read(pkg).unwrap();
        let sig = std::fs::read_to_string(sig).unwrap();
        assert_eq!(check(&bytes, &sig), Ok(()));
        bytes[4096] ^= 1;
        assert!(check(&bytes, &sig).is_err(), "a flipped bit must fail");
    }
}
