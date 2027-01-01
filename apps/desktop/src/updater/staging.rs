//! The downloaded package on disk, from its download to the launch that
//! installs it.

use std::path::{Path, PathBuf};

use base64::Engine;

use crate::paths;

pub fn staging_dir() -> Result<PathBuf, String> {
    Ok(paths::cache()?.join("update"))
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

/// Checks a package's signature: once downloaded, and again before it is
/// installed. It lies on disk for as long as the app keeps running, and is
/// installed with an administrator's rights: whoever can write the cache
/// directory could otherwise have a package of their own installed the moment
/// the user accepts the prompt.
///
/// Both the key and the signature are base64 of minisign's text format.
pub fn verify(pubkey: &str, bytes: &[u8], signature: &str) -> Result<(), String> {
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
    use super::*;

    /// `minisign -G` and `minisign -S`, base64 of each file as Tauri's signer
    /// writes them.
    const KEY: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IG1pbmlzaWduIHB1YmxpYyBrZXk6IHRlc3QKUldULzRSL0s5ajZUejBhcFRPRlMzWlhPUGszeVYyVWtGaWp6RFVCOE5NYWt2eHlxeDFucnNzWG4K";
    const SIGNATURE: &str = "dW50cnVzdGVkIGNvbW1lbnQ6IHNpZ25hdHVyZSBmcm9tIHRhdXJpIHNlY3JldCBrZXkKUlVULzRSL0s5ajZUejM1VEJsOHZnNDl2N3gzTEtLUU9QS2JtL0NQWEdzd3BNRnY1UmxFaXR1SGs2VTRmbzdQVGJHaTNhRkpscnZpSUdZT2dkSWdhTXBVOTViczdhbGZZMmcwPQp0cnVzdGVkIGNvbW1lbnQ6IHRpbWVzdGFtcDowCWZpbGU6cGFja2FnZQpNVWVvVWY3ck85UEdTSWRsYlh0RDV1SWR4Yk5WODdobCthMkpYaDJiOXZBbVZkdWU0WWoyUjVZWDgySGVZTk40dzBCZnJIVmxrS28rdzhlZkNBZkREUT09Cg==";

    #[test]
    fn a_signed_package_verifies_and_a_tampered_one_does_not() {
        assert_eq!(verify(KEY, b"a package\n", SIGNATURE), Ok(()));
        assert!(verify(KEY, b"a packagf\n", SIGNATURE).is_err());
        assert!(verify(KEY, b"a package\n", "bm90IG9uZQ==").is_err());
    }

    #[test]
    fn a_package_without_its_version_is_not_staged() {
        let dir = std::env::temp_dir().join(format!("trem-staging-{}", std::process::id()));
        assert_eq!(staged_version(&dir), None);
        stage(&dir, "26.1.0", b"package").unwrap();
        assert_eq!(staged_version(&dir).as_deref(), Some("26.1.0"));
        std::fs::remove_file(dir.join("version")).unwrap();
        assert_eq!(staged_version(&dir), None);
        let _ = std::fs::remove_dir_all(dir);
    }
}
