//! Over-the-air updates: downloaded in the background whenever one exists,
//! applied the next time the app starts — never while it is running.
//!
//! Installing is not the same act on every platform: it swaps the bundle under
//! the running app on macOS, ends the app for its installer on Windows, and
//! asks for a password on Linux. So nothing is installed mid-session anywhere:
//! a download is staged on disk and installed at the next launch, before the
//! main window is shown.
//!
//! Where a build looks for its next version, and whose signature it accepts,
//! are given when it is built (.github/workflows/release.yml):
//!
//! * `TREM_UPDATER_ENDPOINT` — the manifest's address: the latest release's,
//!   or for a snapshot the snapshots'.
//! * `TREM_UPDATER_PUBKEY` — the public half of the key the packages are
//!   signed with, as Tauri's signer prints it.
//!
//! A build without them does not update itself.

mod install;
pub mod markers;
mod order;
mod staging;

use std::path::Path;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use serde_json::Value;
use tokio::sync::Mutex;

use crate::logging::{fmt_bytes, fmt_dur};
use crate::{http, launch, notify, rt, version};
use staging::{stage, staged_version, staging_dir, verify};

const VERSION: &str = env!("CARGO_PKG_VERSION");

/// How often to look for an update. Matches the legacy client.
const CHECK_EVERY: Duration = Duration::from_secs(300);
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// The launch-time check waits at most this long. A staged package is only
/// installed once the server confirms it is still the latest, and an offline
/// start must not keep the main window hidden waiting for that answer.
const LAUNCH_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// One check at a time: the timer and the settings button share it, and two
/// concurrent downloads would race to write the same staged package.
static BUSY: Mutex<()> = Mutex::const_new(());
type Told = Box<dyn Fn(&str) + Send + Sync>;
/// Told the version that waits for a restart.
static STAGED: OnceLock<Told> = OnceLock::new();

struct Channel {
    endpoint: &'static str,
    pubkey: &'static str,
}

fn channel() -> Result<Channel, String> {
    let given = |value: Option<&'static str>| value.map(str::trim).filter(|v| !v.is_empty());
    let endpoint = given(option_env!("TREM_UPDATER_ENDPOINT"));
    let pubkey = given(option_env!("TREM_UPDATER_PUBKEY"));
    match (endpoint, pubkey) {
        (Some(endpoint), Some(pubkey)) => Ok(Channel { endpoint, pubkey }),
        _ => Err("這一版沒有設定更新來源".into()),
    }
}

/// What a check found, for the settings page.
pub enum Found {
    UpToDate,
    /// Downloaded — by this check or an earlier one — and applied next launch.
    Staged(String),
}

/// What the manifest offers this build.
struct Update {
    version: String,
    url: String,
    signature: String,
}

/// Starts OTA. `reveal` shows (or keeps hidden) the main window; it runs once
/// any staged update has been dealt with, so an install never happens under a
/// window someone is looking at.
pub fn start(
    reveal: impl FnOnce() + Send + 'static,
    staged: impl Fn(&str) + Send + Sync + 'static,
) {
    let _ = STAGED.set(Box::new(staged));
    // The legacy client never updated a development build, and neither does this.
    let off = if cfg!(debug_assertions) {
        Some("開發版不自動更新".to_string())
    } else {
        channel().err()
    };
    if let Some(why) = off {
        log::info!(target: "update", "{why}");
        reveal();
        return;
    }
    rt::spawn(async move {
        if let Err(e) = apply_staged().await {
            log::warn!(target: "update", "已下載的更新這次沒有安裝，留到下次啟動：{e}");
        }
        reveal();
        loop {
            if let Err(e) = check(|_, _| {}).await {
                log::debug!(target: "update", "這次檢查更新沒有完成：{e}");
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Installs the package staged by an earlier session, if it is still the
/// latest. Returns only when nothing was installed: installing restarts the
/// app (or, on Windows, ends it for the installer, which starts it again).
async fn apply_staged() -> Result<(), String> {
    let dir = staging_dir()?;
    let Some(version) = staged_version(&dir) else {
        return Ok(());
    };
    log::info!(target: "update", "啟動時發現已下載的更新 {version}，先確認它仍是最新版");

    // Offline, this fails and the package stays staged for the next launch.
    let channel = channel()?;
    let update = find(&channel, LAUNCH_CHECK_TIMEOUT).await?;

    // Past this point the package is either installed or stale, so it is gone
    // either way — a package that fails to verify or install is fetched afresh
    // rather than retried at every launch.
    let bytes = std::fs::read(dir.join("package"));
    let _ = std::fs::remove_dir_all(&dir);

    // Only a version newer than this build is found, so a match also proves
    // the package is still an upgrade. Anything else is stale: the running
    // version already has it, or a newer one has shipped since, which the
    // background check downloads for the launch after this one.
    let Some(update) = update.filter(|u| u.version == version) else {
        log::info!(target: "update", "已下載的 {version} 不再是最新版，丟棄，改由背景檢查下載新的");
        return Ok(());
    };
    let bytes = bytes.map_err(|e| e.to_string())?;
    verify(channel.pubkey, &bytes, &update.signature).inspect_err(|e| {
        log::error!(target: "update", "{version} 的簽章驗證失敗，不安裝：{e}");
    })?;

    log::info!(target: "update", "安裝已下載的更新 {version}，完成後重新啟動");
    // The relaunch keeps this process's arguments, so the marker is what tells
    // the next launch it is the update's rather than the login item's.
    markers::RELAUNCH.leave();
    let exe = launch::exe()?;
    let installed = tokio::task::block_in_place(|| install::install(&bytes, &dir, exe));
    if let Err(e) = installed {
        markers::RELAUNCH.clear();
        return Err(e);
    }
    let _ = std::fs::remove_dir_all(&dir);
    launch::restart()
}

/// Looks for a newer version and downloads it. `progress` is told how many
/// bytes have come, and of how many.
pub async fn check(progress: impl Fn(u64, Option<u64>)) -> Result<Found, String> {
    let channel = channel()?;
    let _one_at_a_time = BUSY.lock().await;

    let found = find(&channel, CHECK_TIMEOUT).await;
    let found = found.inspect_err(|e| log::warn!(target: "update", "檢查更新失敗：{e}"))?;
    let Some(update) = found else {
        log::debug!(target: "update", "已是最新版 {VERSION}");
        return Ok(Found::UpToDate);
    };
    let version = &update.version;
    let dir = staging_dir()?;
    if staged_version(&dir).as_ref() == Some(version) {
        log::debug!(target: "update", "{version} 已經下載好了，等重新啟動");
    } else {
        log::info!(target: "update", "有新版本 {version}（目前 {VERSION}），開始下載");
        let downloaded = download(&channel, &update, &dir, progress).await;
        downloaded.inspect_err(|e| log::warn!(target: "update", "下載 {version} 失敗：{e}"))?;
        notify::show(
            format!("TREM Lite {} 已下載", version::label(version)),
            "將在下次啟動時自動更新。".into(),
        );
    }
    if let Some(staged) = STAGED.get() {
        staged(version);
    }
    Ok(Found::Staged(update.version))
}

/// What the channel offers beyond this version, if anything.
async fn find(channel: &Channel, timeout: Duration) -> Result<Option<Update>, String> {
    let client = http::client(Some(timeout))?;
    let answer = client.get(channel.endpoint).send().await;
    let answer = answer.map_err(|e| e.to_string())?;
    // Nothing has been published to update to: not an error to show anyone.
    if answer.status() == reqwest::StatusCode::NOT_FOUND {
        log::debug!(target: "update", "還沒有發布任何更新資訊");
        return Ok(None);
    }
    let answer = answer.error_for_status().map_err(|e| e.to_string())?;
    let text = answer.text().await.map_err(|e| e.to_string())?;
    let manifest = serde_json::from_str(&text).map_err(|e| e.to_string())?;
    offered(&manifest, &install::targets(), VERSION)
}

/// The manifest is Tauri's: `{ version, platforms: { name: { url, signature } } }`.
fn offered(manifest: &Value, targets: &[String], current: &str) -> Result<Option<Update>, String> {
    let version = manifest["version"].as_str().ok_or("更新資訊沒有版本")?;
    let version = version.trim_start_matches('v');
    if !order::is_newer(version, current) {
        return Ok(None);
    }
    let platforms = &manifest["platforms"];
    let package = targets.iter().find_map(|name| {
        let package = platforms.get(name)?;
        let text = |key| Some(package.get(key)?.as_str()?.to_string());
        Some(Update {
            version: version.into(),
            url: text("url")?,
            signature: text("signature")?,
        })
    });
    match package {
        Some(update) if update.url.starts_with("https://") => Ok(Some(update)),
        Some(_) => Err("更新檔的網址不是 https".into()),
        None => Err(format!("{version} 沒有 {} 的更新檔", targets.join("、"))),
    }
}

async fn download(
    channel: &Channel,
    update: &Update,
    dir: &Path,
    progress: impl Fn(u64, Option<u64>),
) -> Result<(), String> {
    let started = Instant::now();
    let answer = http::client(None)?.get(&update.url).send().await;
    let answer = answer.and_then(|a| a.error_for_status());
    let mut answer = answer.map_err(|e| e.to_string())?;
    let total = answer.content_length();
    let mut bytes = Vec::new();
    while let Some(chunk) = answer.chunk().await.map_err(|e| e.to_string())? {
        bytes.extend_from_slice(&chunk);
        progress(bytes.len() as u64, total);
    }
    verify(channel.pubkey, &bytes, &update.signature)?;
    stage(dir, &update.version, &bytes)?;
    log::info!(
        target: "update",
        "{} 下載完成（{}，花了 {}），下次啟動時安裝",
        update.version,
        fmt_bytes(bytes.len() as u64),
        fmt_dur(started.elapsed())
    );
    Ok(())
}

/// Restart to install the staged update (it is installed at launch, before the
/// window shows). `hidden`: the main window is hidden, so the app comes back
/// hidden as well.
pub fn restart(hidden: bool) -> ! {
    if hidden {
        markers::HIDDEN.leave();
    }
    let window = if hidden {
        "隱藏中，重啟後維持隱藏"
    } else {
        "顯示中"
    };
    log::info!(target: "update", "重新啟動以安裝已下載的更新（主視窗{window}）");
    launch::restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_manifest_offers_this_systems_package() {
        let manifest = serde_json::json!({
            "version": "26.2.0",
            "platforms": {
                "linux-x86_64": { "url": "https://x/any", "signature": "s" },
                "linux-x86_64-deb": { "url": "https://x/deb", "signature": "s" },
                "windows-x86_64": { "url": "http://x/exe", "signature": "s" },
            },
        });
        let ask = |names: &[&str], current| {
            let names: Vec<_> = names.iter().map(|n| n.to_string()).collect();
            offered(&manifest, &names, current)
        };
        let found = ask(&["linux-x86_64-deb", "linux-x86_64"], "26.1.0").unwrap();
        assert_eq!(found.unwrap().url, "https://x/deb");
        assert!(ask(&["linux-x86_64"], "26.2.0").unwrap().is_none());
        assert!(ask(&["darwin-aarch64"], "26.1.0").is_err());
        assert!(ask(&["windows-x86_64"], "26.1.0").is_err(), "not over http");
    }
}
