//! Where the camera looks: at the earthquake, until the user moves the map by
//! hand. The camera itself is the window's (src/map); this decides its place.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::event::Event;
use super::types::Coord;
use super::{Camera, Effect, Engine};
use crate::config::Config;

/// The quickest the camera follows a change: a frame every 0.5 s must not
/// restart the move before it lands.
const GAP: Duration = Duration::from_millis(800);

/// The user moved the map: the camera stays where they put it until the
/// locate button.
static LOCKED: AtomicBool = AtomicBool::new(false);

pub fn locked() -> bool {
    LOCKED.load(Ordering::Relaxed)
}

/// Set by the window: a hand on the map locks, the locate button unlocks
/// ([`Engine::locate`]). `how` the map was moved, for the log.
pub fn lock(how: &str) {
    if !LOCKED.swap(true, Ordering::Relaxed) {
        log::debug!(target: "focus", "使用者{how}地圖，自動聚焦暫停，按定位鈕恢復");
    }
}

fn unlock() {
    if LOCKED.swap(false, Ordering::Relaxed) {
        log::debug!(target: "focus", "自動聚焦恢復");
    }
}

/// Whether the camera may move by itself at all: the user's setting.
pub fn auto_zoom(config: &Config) -> bool {
    !config.on("graphics-block-auto-zoom")
}

#[derive(Default)]
pub struct Focus {
    last: Option<Instant>,
    pending: bool,
    /// The triggered stations the camera last followed.
    followed: Vec<Coord>,
    /// Where the camera was last sent, if nobody has moved it since: sending
    /// it there again, as every idle frame would, is nothing to do.
    aimed: Option<Camera>,
}

impl Engine {
    pub(super) fn focus_start(&mut self) {
        self.every(Duration::from_secs(3), Engine::focus);
    }

    pub(super) fn focus_on(&mut self, event: &Event) {
        match event {
            Event::EewRelease(_) | Event::EewUpdate(_) | Event::EewEnd(_) => self.focus(),
            // The triggered stations change: follow at once rather than at the
            // next three-second tick, which left a short trigger never
            // followed at all.
            Event::Rts => {
                if self.active.triggered != self.focus.followed {
                    self.focus.followed = self.active.triggered.clone();
                    self.focus_soon();
                }
            }
            // Brought forward, by an alert or by hand: where things are, now.
            Event::MainWindowHidden(false) => self.focus_soon(),
            _ => {}
        }
    }

    /// Focus now, or — within [`GAP`] of the last — once that has passed,
    /// however many changes came meanwhile.
    fn focus_soon(&mut self) {
        if self.focus.pending {
            return;
        }
        let wait = self
            .focus
            .last
            .map_or(Duration::ZERO, |at| GAP.saturating_sub(at.elapsed()));
        if wait.is_zero() {
            self.focus.last = Some(Instant::now());
            return self.focus();
        }
        self.focus.pending = true;
        self.after(wait, |e| {
            e.focus.pending = false;
            e.focus.last = Some(Instant::now());
            e.focus();
        });
    }

    /// Point the camera at what is happening, unless the user holds it or
    /// turned auto-zoom off.
    pub(super) fn focus(&mut self) {
        let mut places: Vec<Coord> = match &self.view.map.overlay {
            Some(overlay) => overlay.marks.iter().map(|m| m.1).collect(),
            None => Vec::new(),
        };
        if places.is_empty() {
            places = self.active.triggered.clone();
            places.extend(self.active.eews.iter().map(|e| Coord {
                lon: e.eq.lon,
                lat: e.eq.lat,
            }));
        }
        if !places.is_empty() {
            self.camera(Camera::Places(places));
        } else if self.view.map.report.is_none() {
            self.camera(Camera::Home);
        }
    }

    fn camera(&mut self, camera: Camera) {
        if locked() {
            self.focus.aimed = None;
        } else if auto_zoom(&self.config) && self.focus.aimed.as_ref() != Some(&camera) {
            self.focus.aimed = Some(camera.clone());
            self.effect(Effect::Camera(camera));
        }
    }

    /// Fit the report on the map, if there is one.
    pub(super) fn fit_report(&mut self) {
        let Some(report) = &self.view.map.report else {
            return;
        };
        let towns = report.list.0.iter().flat_map(|(_, county)| &county.town.0);
        let places: Vec<Coord> = towns
            .map(|(_, t)| Coord {
                lon: t.lon,
                lat: t.lat,
            })
            .collect();
        if !places.is_empty() {
            self.camera(Camera::Places(places));
        }
    }

    /// The locate button: the camera is the app's again.
    pub fn locate(&mut self) {
        unlock();
        self.aim_again();
    }

    /// The map was resized, or a replay came between: send the camera to its
    /// place again.
    pub fn aim_again(&mut self) {
        self.focus.aimed = None;
        if !auto_zoom(&self.config) {
            // The button still brings Taiwan back.
            self.effect(Effect::Camera(Camera::Home));
        } else if self.view.map.report.is_some() {
            self.fit_report();
        } else {
            self.focus();
        }
    }

    pub(super) fn focus_config_changed(&mut self, before: &Config) {
        let on = auto_zoom(&self.config);
        if on == auto_zoom(before) {
            return;
        }
        if !on {
            // Return to the normal Taiwan view as soon as auto-zoom is disabled.
            unlock();
        }
        self.aim_again();
    }
}
