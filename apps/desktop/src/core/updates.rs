//! A downloaded update, waiting for a restart. The updater (src/updater)
//! downloads in the background and installs at the next launch; this tells the
//! user one is ready — the note above the clock — and, with 自動重新啟動以完成
//! 更新 on (the default), restarts for it once nothing is going on: no EEW, no
//! station alert, no report over the map, no replay, and no event for
//! [`QUIET_MS`]. An earthquake is never the moment.

use std::time::Duration;

use super::event::Event;
use super::types::Mode;
use super::{clock, Effect, Engine};
use crate::logging::fmt_dur;
use crate::version;

/// How long after the last event the app must stay quiet before it restarts.
const QUIET_MS: i64 = 5 * 60 * 1000;
const CHECK: Duration = Duration::from_secs(10);

#[derive(Default)]
pub struct Updates {
    last_event: i64,
}

fn auto_restart(e: &Engine) -> bool {
    e.config.on("update-auto-restart")
}

impl Engine {
    pub(super) fn updates_on(&mut self, event: &Event) {
        if matches!(
            event,
            Event::EewRelease(_)
                | Event::EewUpdate(_)
                | Event::RtsShindo0
                | Event::IntensityRelease(_)
                | Event::ReportRelease { .. }
        ) {
            self.updates.last_event = clock::real_now();
        }
    }

    /// The updater has `version` downloaded.
    pub fn update_staged(&mut self, version: &str) {
        let label = version::label(version);
        let waiting = self.view.panel.update.replace(label.clone()).is_some();
        self.emit(Event::UpdateReady(label.clone()));
        if auto_restart(self) {
            let quiet = fmt_dur(Duration::from_millis(QUIET_MS as u64));
            log::info!(target: "update", "更新 {label} 等待重新啟動：沒有預警、測站警報、震度速報、重播，且 {quiet} 沒有新事件時自動重啟");
        } else {
            log::info!(target: "update", "更新 {label} 等待重新啟動：自動重啟已關閉，等使用者按");
        }
        if !waiting {
            self.every(CHECK, Engine::restart_when_quiet);
        }
    }

    fn restart_when_quiet(&mut self) {
        let quiet = clock::real_now() - self.updates.last_event;
        let calm = self.mode == Mode::Live
            && self.active.eews.is_empty()
            && !self.active.rts_alert
            && !self.overlay.shown()
            && quiet > QUIET_MS;
        if calm && auto_restart(self) {
            let label = self.view.panel.update.clone().unwrap_or_default();
            log::info!(target: "update", "已安靜超過 5 分鐘，自動重新啟動以完成更新 {label}");
            self.effect(Effect::Restart);
        }
    }
}
