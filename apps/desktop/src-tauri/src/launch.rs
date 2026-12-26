//! Whether the app opens its main window at launch or stays in the tray.

use tauri::{AppHandle, Manager};

use crate::window;
#[cfg(desktop)]
use crate::{config, updater::markers};

/// The argument the login item starts the app with.
pub const LOGIN_ARG: &str = "--start";

/// Whether this launch keeps the main window in the tray. Read before
/// [`reveal`], which clears the markers it goes by.
pub fn starts_hidden(app: &AppHandle) -> bool {
    let login_launch = std::env::args_os().any(|arg| arg == LOGIN_ARG);
    #[cfg(desktop)]
    {
        launch_hidden(
            login_launch,
            config::check_box(app, "autostart-show-window").unwrap_or(false),
            markers::HIDDEN.is_fresh(app),
            markers::RELAUNCH.is_fresh(app),
            // Same default as default.yml: a missing key means on.
            config::check_box(app, "update-show-window").unwrap_or(true),
        )
    }
    #[cfg(not(desktop))]
    {
        let _ = app;
        login_launch
    }
}

/// Decide whether to hide the window, including when an update relaunch
/// inherits the login argument before the first window has been shown.
#[cfg(desktop)]
fn launch_hidden(
    login_launch: bool,
    show_at_login: bool,
    hidden_restart: bool,
    update_relaunch: bool,
    show_after_update: bool,
) -> bool {
    (hidden_restart || (login_launch && !show_at_login)) && !(update_relaunch && show_after_update)
}

/// Shows the main window, or leaves it in the tray, once nothing at launch can
/// restart the app any more.
pub fn reveal(app: &AppHandle, hidden: bool) {
    #[cfg(desktop)]
    {
        markers::HIDDEN.clear(app);
        markers::RELAUNCH.clear(app);
    }
    if hidden {
        log::info!(target: "app", "隱藏啟動（開機自動啟動或更新後重啟）：只在系統匣");
        window::hide_main(app);
    } else if let Some(window) = app.get_webview_window("main") {
        let _ = window.center();
        let _ = window.show();
    }
}

#[cfg(all(test, desktop))]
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
