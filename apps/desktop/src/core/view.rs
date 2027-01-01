//! What there is to draw: published whole by the engine whenever it changed,
//! read by the windows. Parts are behind `Arc`s, so a copy costs nothing and
//! what did not change is seen to be the same.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::event::Event;
use super::types::{Coord, Eew, Mode, Report};
use super::{geo, level, Effect, Engine};

/// A station on the map.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Dot {
    /// A circle in a colour of the palette (rts.rs).
    Quiet { color: u8, at: Coord },
    /// Triggered: its level's icon, or at level 0 a circle in that colour.
    Triggered { level: u8, at: Coord },
}

/// Which scale a set of levels is on.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Scale {
    #[default]
    Intensity,
    /// Long-period ground motion, 1–4.
    Lpgm,
}

/// A finished report laid over the map for a few seconds.
#[derive(Clone, PartialEq, Debug)]
pub struct Overlay {
    pub scale: Scale,
    pub marks: Vec<(u8, Coord)>,
}

/// The towns coloured by level; one at level 0 keeps the map's own colour.
#[derive(Clone, PartialEq, Debug, Default)]
pub struct Towns {
    pub scale: Scale,
    pub levels: BTreeMap<u32, u8>,
}

/// An earthquake the station feed found, drawn in the detection boxes' place.
#[derive(Clone, PartialEq, Debug)]
pub struct QuakeWave {
    pub at: Coord,
    pub depth: f64,
    /// ms.
    pub origin: i64,
    pub level: u8,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct MapView {
    pub dots: Arc<Vec<Dot>>,
    pub towns: Arc<Towns>,
    /// While it is up the station dots are faded.
    pub overlay: Option<Arc<Overlay>>,
    pub report: Option<Arc<Report>>,
    pub eews: Arc<Vec<Eew>>,
    /// The detection boxes in alert, with their level.
    pub boxes: BTreeMap<u32, u8>,
    pub quakes: Vec<QuakeWave>,
    /// The strongest level an EEW is expected to bring; 0 for none.
    pub expected: u8,
}

/// The EEW card: one warning at a time.
#[derive(Clone, PartialEq, Debug)]
pub struct EewCard {
    pub eew: Eew,
    /// `CWA`, with `1/2` when there are several.
    pub unit: String,
}

/// Without a warning, the places where stations are triggered.
#[derive(Clone, PartialEq, Debug)]
pub struct TriggerCard {
    pub max: u8,
    pub places: Vec<String>,
}

/// The chosen station's reading.
#[derive(Clone, PartialEq, Debug)]
pub struct StationReadout {
    pub place: String,
    pub i: f64,
    pub pga: f64,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Panel {
    pub eew: Option<EewCard>,
    pub trigger: Option<TriggerCard>,
    pub station: Option<StationReadout>,
    /// See rts.rs, `ShakeGrid`.
    pub shake_level: i64,
    pub triggered: usize,
    /// The towns shaken in the last minute, strongest first.
    pub ranking: Vec<(u8, String)>,
    pub max_level: u8,
    pub max_pga: f64,
    pub max_pga_level: u8,
    /// A second trigger soon after the last.
    pub unstable: bool,
    pub offline: bool,
    /// When live data last came, ms; 0 for never.
    pub last_data: i64,
    /// The label of an update that waits for a restart.
    pub update: Option<String>,
    pub reports: Arc<Vec<Report>>,
    /// The shake report under way: its time and highest level.
    pub survey: Option<(i64, u8)>,
    /// The report being replayed.
    pub replayed: Option<String>,
    pub mode: Mode,
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct View {
    pub map: MapView,
    pub panel: Panel,
}

impl View {
    /// Whether the EEW card has something to say: what PiP is shown for.
    pub fn alerting(&self) -> bool {
        self.panel.eew.is_some() || self.panel.trigger.is_some()
    }
}

/// An EEW this close (km, horizontal) to an earthquake of the station feed is
/// taken to be the same one: its own rings show it.
const EEW_NEAR_KM: f64 = 50.0;

impl Engine {
    /// The last handler: what the map draws straight from the domain's state.
    pub(super) fn view_on(&mut self, event: &Event) {
        if matches!(event, Event::Rts | Event::ModeReset) {
            let rts = self.active.rts.clone();
            self.view.map.boxes = rts.as_ref().map(|r| r.boxes.clone()).unwrap_or_default();
        }
    }

    /// The earthquakes the station feed lists, while boxes are out: the feed
    /// keeps one listed for 240 s after its origin, but it stops flashing when
    /// the boxes would. Each one's level is the highest among the triggered
    /// stations nearest to it.
    fn quake_waves(&self) -> Vec<QuakeWave> {
        let Some(rts) = self.active.rts.as_ref().filter(|r| !r.boxes.is_empty()) else {
            return Vec::new();
        };
        let mut waves: Vec<QuakeWave> = rts
            .quakes
            .iter()
            .map(|q| QuakeWave {
                at: Coord {
                    lon: q.lon,
                    lat: q.lat,
                },
                depth: q.depth,
                origin: (q.origin * 1000.0) as i64,
                level: 0,
            })
            .collect();
        for (id, reading) in rts.stations.iter().filter(|(_, r)| r.alert) {
            let nearest = match &waves[..] {
                [_] => Some(0),
                _ => self.stations.get(id).and_then(|s| s.at()).and_then(|at| {
                    let km = |w: &QuakeWave| geo::distance(w.at.lat, w.at.lon, at.lat, at.lon);
                    (0..waves.len()).min_by(|&a, &b| km(&waves[a]).total_cmp(&km(&waves[b])))
                }),
            };
            if let Some(n) = nearest.filter(|&n| n < waves.len()) {
                waves[n].level = waves[n].level.max(level::of(reading.i));
            }
        }
        let warned = |w: &QuakeWave| {
            self.active
                .eews
                .iter()
                .any(|e| geo::distance(w.at.lat, w.at.lon, e.eq.lat, e.eq.lon) <= EEW_NEAR_KM)
        };
        waves.retain(|w| !warned(w));
        waves
    }

    /// Send the windows what there is to draw, if it changed.
    pub(super) fn publish(&mut self) {
        if *self.view.map.eews != self.active.eews {
            self.view.map.eews = Arc::new(self.active.eews.clone());
        }
        // An earthquake listed takes the boxes' place, warned about or not.
        let listed = self
            .active
            .rts
            .as_ref()
            .is_some_and(|r| !r.quakes.is_empty());
        self.view.map.quakes = self.quake_waves();
        if listed {
            self.view.map.boxes.clear();
        }
        self.view.panel.mode = self.mode;
        if *self.shown != self.view {
            self.shown = Arc::new(self.view.clone());
            let view = self.shown.clone();
            self.effect(Effect::Show(view));
        }
    }
}
