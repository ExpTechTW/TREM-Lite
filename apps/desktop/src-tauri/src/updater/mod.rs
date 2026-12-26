//! Over-the-air updates: downloaded in the background whenever one exists,
//! applied the next time the app starts — never while it is running.
//!
//! Installing is not the same act on every platform. For the macOS bundle it
//! swaps files under the running app, which is harmless until it needs an
//! administrator password; on Windows the plugin hands over to the installer
//! and calls `exit(0)`; the Linux .deb asks for a password through pkexec. So
//! nothing is installed mid-session anywhere: a download is staged
//! on disk and installed at the next launch, before the main window is shown.

mod channel;
pub mod markers;
mod staging;

use std::path::Path;
use std::time::{Duration, Instant};

use serde::Serialize;
use tauri::async_runtime::Mutex;
use tauri::ipc::Channel;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_notification::NotificationExt;
use tauri_plugin_updater::Update;

use crate::logging::{fmt_bytes, fmt_dur};
use staging::{stage, staged_version, staging_dir, verify};

/// How often to look for an update. Matches the legacy client.
const CHECK_EVERY: Duration = Duration::from_secs(300);

/// The launch-time check waits at most this long. A staged package is only
/// installed once the server confirms it is still the latest, and an offline
/// start must not keep the main window hidden waiting for that answer.
const LAUNCH_CHECK_TIMEOUT: Duration = Duration::from_secs(5);

/// One check at a time: the timer and the settings button share it, and two
/// concurrent downloads would race to write the same staged package.
#[derive(Default)]
pub struct UpdaterState(Mutex<()>);

/// What a check found, for the settings page.
#[derive(Serialize)]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum CheckResult {
    UpToDate {
        current: String,
    },
    /// Downloaded — by this check or an earlier one — and applied next launch.
    Staged {
        version: String,
    },
}

#[derive(Clone, Serialize)]
pub struct Progress {
    downloaded: u64,
    total: Option<u64>,
}

/// Starts OTA. `reveal` shows (or keeps hidden) the main window; it runs once
/// any staged update has been dealt with, so an install never happens under a
/// window someone is looking at.
pub fn start(app: &AppHandle, reveal: impl FnOnce(&AppHandle) + Send + 'static) {
    // The legacy client never updated a development build, and neither does this.
    if cfg!(debug_assertions) {
        log::info!("開發版不自動更新");
        reveal(app);
        return;
    }
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = apply_staged(&app).await {
            log::warn!("已下載的更新這次沒有安裝，留到下次啟動：{e}");
        }
        reveal(&app);
        loop {
            if let Err(e) = check_and_stage(&app, |_, _| {}).await {
                log::debug!("這次檢查更新沒有完成：{e}");
            }
            tokio::time::sleep(CHECK_EVERY).await;
        }
    });
}

/// Installs the package staged by an earlier session, if it is still the
/// latest. Returns only when nothing was installed: installing restarts the app
/// (or, on Windows, exits it for the installer, which relaunches it).
async fn apply_staged(app: &AppHandle) -> Result<(), String> {
    let dir = staging_dir(app)?;
    let Some(version) = staged_version(&dir) else {
        return Ok(());
    };
    log::info!("啟動時發現已下載的更新 {version}，先確認它仍是最新版");

    // Offline, this fails and the package stays staged for the next launch.
    let update = channel::updater(app)?
        .timeout(LAUNCH_CHECK_TIMEOUT)
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?;

    // Past this point the package is either installed or stale, so it is gone
    // either way — a package that fails to verify or install is fetched afresh
    // rather than retried at every launch.
    let bytes = std::fs::read(dir.join("package"));
    let _ = std::fs::remove_dir_all(&dir);

    // `check` only answers with a version newer than this build, so a match also
    // proves the package is still an upgrade. Anything else is stale: the
    // running version already has it, or a newer one has shipped since, which
    // the background check downloads for the launch after this one.
    let Some(update) = update.filter(|u| u.version == version) else {
        log::info!("已下載的 {version} 不再是最新版，丟棄，改由背景檢查下載新的");
        return Ok(());
    };
    let bytes = bytes.map_err(|e| e.to_string())?;
    verify(app, &bytes, &update.signature).inspect_err(|e| {
        log::error!("{version} 的簽章驗證失敗，不安裝：{e}");
    })?;

    log::info!("安裝已下載的更新 {version}，完成後重新啟動");
    // The relaunch keeps this process's arguments (and, on Windows, is done by
    // the installer with them), so the marker is what tells the next launch it
    // is the update's rather than the login item's.
    markers::RELAUNCH.leave(app);
    if let Err(e) = update.install(bytes) {
        markers::RELAUNCH.clear(app);
        return Err(e.to_string());
    }
    app.restart()
}

async fn check_and_stage(
    app: &AppHandle,
    progress: impl Fn(u64, Option<u64>),
) -> Result<CheckResult, String> {
    let state = app.state::<UpdaterState>();
    let _one_at_a_time = state.0.lock().await;

    let current = app.package_info().version.to_string();
    let Some(update) = find_update(app, &current).await? else {
        log::debug!("已是最新版 {current}");
        return Ok(CheckResult::UpToDate { current });
    };
    log::info!("有新版本 {}（目前 {current}），開始下載", update.version);

    let dir = staging_dir(app)?;
    if staged_version(&dir).as_deref() == Some(update.version.as_str()) {
        log::debug!("{} 已經下載好了，等重新啟動", update.version);
    } else {
        download(&update, &dir, progress).await?;
        notify_downloaded(app, &update.version);
    }
    let _ = app.emit("update-staged", &update.version);
    Ok(CheckResult::Staged {
        version: update.version,
    })
}

/// What this build's channel offers beyond `current`, if anything.
async fn find_update(app: &AppHandle, current: &str) -> Result<Option<Update>, String> {
    log::debug!(
        "檢查更新：目前 {current}，{}通道",
        if channel::is_snapshot(app) {
            "快照（Pages 上的 snapshot.json）"
        } else {
            "正式版（releases/latest）"
        }
    );
    let checked = channel::updater(app)?
        .build()
        .map_err(|e| e.to_string())?
        .check()
        .await;
    match checked {
        Ok(update) => Ok(update),
        // Every endpoint answered, none with a manifest: nothing has been
        // published to update to (for a release build, until the first
        // release is). Not an error to show anyone.
        Err(tauri_plugin_updater::Error::ReleaseNotFound) => {
            log::debug!("這個通道還沒有發布任何更新資訊");
            Ok(None)
        }
        Err(e) => {
            log::warn!("檢查更新失敗：{e}");
            Err(e.to_string())
        }
    }
}

async fn download(
    update: &Update,
    dir: &Path,
    progress: impl Fn(u64, Option<u64>),
) -> Result<(), String> {
    let mut downloaded = 0u64;
    let started = Instant::now();
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                progress(downloaded, total);
            },
            || {},
        )
        .await
        .map_err(|e| {
            log::warn!("下載 {} 失敗：{e}", update.version);
            e.to_string()
        })?;
    stage(dir, &update.version, &bytes)?;
    log::info!(
        "{} 下載完成（{}，花了 {}），下次啟動時安裝",
        update.version,
        fmt_bytes(bytes.len() as u64),
        fmt_dur(started.elapsed())
    );
    Ok(())
}

fn notify_downloaded(app: &AppHandle, version: &str) {
    let _ = app
        .notification()
        .builder()
        .title(format!(
            "TREM Lite {} 已下載",
            crate::version::label(version)
        ))
        .body("將在下次啟動時自動更新。")
        .show();
}

/// The settings page's "check now": the same check and download, with progress.
#[tauri::command]
pub async fn update_check(
    app: AppHandle,
    on_progress: Channel<Progress>,
) -> Result<CheckResult, String> {
    log::info!("使用者按下「檢查更新」");
    check_and_stage(&app, |downloaded, total| {
        let _ = on_progress.send(Progress { downloaded, total });
    })
    .await
}

/// The version downloaded and waiting for a restart, if any: for a window that
/// opens after `update-staged` was sent.
#[tauri::command]
pub fn update_pending(app: AppHandle) -> Option<String> {
    staging_dir(&app).ok().and_then(|dir| staged_version(&dir))
}

/// Restart to install the staged update (it is installed at launch, before the
/// window shows). `hidden`: the main window is hidden, so the app comes back
/// hidden as well.
#[tauri::command]
pub fn update_restart(app: AppHandle, hidden: bool) {
    if hidden {
        markers::HIDDEN.leave(&app);
    }
    log::info!(
        "重新啟動以安裝已下載的更新（主視窗{}）",
        if hidden {
            "隱藏中，重啟後維持隱藏"
        } else {
            "顯示中"
        }
    );
    app.restart();
}

/// Decide whether to hide the window, including when an update relaunch
/// inherits the login argument before the first window has been shown.
pub fn launch_hidden(
    login_launch: bool,
    show_at_login: bool,
    hidden_restart: bool,
    update_relaunch: bool,
    show_after_update: bool,
) -> bool {
    (hidden_restart || (login_launch && !show_at_login)) && !(update_relaunch && show_after_update)
}

#[cfg(test)]
mod launch_tests {
    use super::launch_hidden;

    #[test]
    fn login_launch_respects_window_setting() {
        assert!(launch_hidden(true, false, false, false, true));
        assert!(!launch_hidden(true, true, false, false, true));
    }

    #[test]
    fn update_relaunch_respects_update_setting_and_previous_window_state() {
        for show_at_login in [false, true] {
            assert!(!launch_hidden(true, show_at_login, true, true, true));
            assert!(launch_hidden(true, show_at_login, true, true, false));
            assert_eq!(
                launch_hidden(true, show_at_login, false, true, false),
                !show_at_login
            );
        }
    }

    #[test]
    fn ordinary_launch_shows_the_window() {
        assert!(!launch_hidden(false, false, false, false, true));
        assert!(!launch_hidden(false, true, false, false, false));
    }
}
