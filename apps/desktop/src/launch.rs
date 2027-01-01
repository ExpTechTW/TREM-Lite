//! How this run was started, whether it opens its window, and how the app
//! starts itself again.

use std::path::PathBuf;
use std::sync::OnceLock;

use crate::updater::markers;
use crate::{autostart, config, instance};

/// Read at the start: once an update has replaced the file, the system no
/// longer knows it by this path.
static EXE: OnceLock<PathBuf> = OnceLock::new();

pub fn remember_exe() {
    if let Ok(exe) = std::env::current_exe() {
        let _ = EXE.set(exe);
    }
}

pub fn exe() -> Result<&'static PathBuf, String> {
    EXE.get().ok_or_else(|| "own path unknown".into())
}

/// Whether this launch keeps the main window in the tray. Read before the
/// window is revealed, which clears the markers it goes by.
pub fn starts_hidden() -> bool {
    let config = config::get();
    launch_hidden(
        std::env::args_os().any(|arg| arg == autostart::ARG),
        config.on("autostart-show-window"),
        markers::HIDDEN.is_fresh(),
        markers::RELAUNCH.is_fresh(),
        // Same default as default.yml: a missing key means on.
        config.switch("update-show-window").unwrap_or(true),
    )
}

/// Decide whether to hide the window, including when an update relaunch
/// inherits the login argument before the first window has been shown.
fn launch_hidden(
    login_launch: bool,
    show_at_login: bool,
    hidden_restart: bool,
    update_relaunch: bool,
    show_after_update: bool,
) -> bool {
    (hidden_restart || (login_launch && !show_at_login)) && !(update_relaunch && show_after_update)
}

/// Starts a new copy with this one's arguments, and ends this one.
pub fn restart() -> ! {
    instance::release();
    let started = exe().and_then(|exe| {
        std::process::Command::new(exe)
            .args(std::env::args_os().skip(1))
            .spawn()
            .map_err(|e| e.to_string())
    });
    if let Err(e) = started {
        log::error!(target: "app", "重新啟動失敗：{e}");
    }
    exit()
}

/// The app's end, which is the last line of every run's log. The other
/// threads have nothing to finish.
pub fn exit() -> ! {
    log::info!(target: "app", "程式結束");
    log::logger().flush();
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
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
