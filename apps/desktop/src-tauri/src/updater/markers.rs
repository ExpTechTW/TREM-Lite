//! Empty files one run of the app leaves for the next, to say why it restarted.

use std::path::PathBuf;
use std::time::Duration;

use tauri::{AppHandle, Manager};

pub struct Marker {
    name: &'static str,
    /// A marker older than this no longer counts.
    ttl: Duration,
}

/// Left by [`super::update_restart`] when the main window is hidden, so the
/// restarted app comes back hidden too. Honoured only this long, lest a crash
/// before it is cleared hide the window from a later, ordinary launch. It stays
/// until the window has been dealt with, so a second restart — the install at
/// launch — keeps it hidden too.
pub const HIDDEN: Marker = Marker {
    name: "restart-hidden",
    ttl: Duration::from_secs(120),
};

/// Left just before an installed update restarts the app. The relaunch inherits
/// this process's arguments — `--start` among them when it came from the login
/// item — and they would otherwise keep the updated app in the tray. This says
/// the launch is the update's, not the login item's.
pub const RELAUNCH: Marker = Marker {
    name: "update-relaunch",
    ttl: Duration::from_secs(30 * 60),
};

impl Marker {
    fn path(&self, app: &AppHandle) -> Option<PathBuf> {
        let dir = app.path().app_local_data_dir().ok()?;
        Some(dir.join(self.name))
    }

    pub fn leave(&self, app: &AppHandle) {
        if let Some(path) = self.path(app) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, "");
        }
    }

    pub fn is_fresh(&self, app: &AppHandle) -> bool {
        self.path(app)
            .and_then(|path| std::fs::metadata(path).and_then(|m| m.modified()).ok())
            .and_then(|at| at.elapsed().ok())
            .is_some_and(|age| age < self.ttl)
    }

    pub fn clear(&self, app: &AppHandle) {
        if let Some(path) = self.path(app) {
            let _ = std::fs::remove_file(path);
        }
    }
}
