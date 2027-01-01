//! What a finished report lays over the map for a few seconds: its towns
//! coloured, a marker on each, and the station dots faded beneath. A shake
//! report or a long-period one; one going up takes the other down.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::Duration;

use super::event::Event;
use super::types::{Coord, Intensity, Lpgm};
use super::view::{self, Scale};
use super::{geo, Engine};

const INTENSITY_SHOWN: Duration = Duration::from_millis(7_500);
const LPGM_SHOWN: Duration = Duration::from_secs(15);

#[derive(Default)]
pub struct Overlay {
    up: bool,
    /// Counts what went up, so a timer takes down only its own.
    number: u64,
}

impl Overlay {
    pub fn shown(&self) -> bool {
        self.up
    }
}

impl Engine {
    pub(super) fn overlay_on(&mut self, event: &Event) {
        match event {
            Event::IntensityRelease(report) | Event::IntensityUpdate(report) => {
                self.show_intensity(report);
            }
            Event::IntensityEnd(_) => {
                self.view.panel.survey = None;
                self.draw_estimate();
            }
            Event::LpgmRelease(report) => self.show_lpgm(report),
            Event::ModeReset => {
                self.overlay.up = false;
                self.view.map.overlay = None;
                self.view.panel.survey = None;
                self.draw_estimate();
            }
            _ => {}
        }
    }

    fn show_intensity(&mut self, report: &Intensity) {
        let mut towns = BTreeMap::new();
        // Lowest first, so a town listed twice keeps the higher.
        for (&level, codes) in &report.area {
            towns.extend(codes.iter().map(|&code| (code, level.min(9))));
        }
        let marks = towns
            .iter()
            .filter_map(|(&code, &i)| Some((i, geo::town_of(code)?.at)))
            .collect();
        self.lay(Scale::Intensity, marks, towns, INTENSITY_SHOWN);
        self.view.panel.survey = Some((report.id, report.max));
    }

    fn show_lpgm(&mut self, report: &Lpgm) {
        let mut towns: BTreeMap<u32, u8> = BTreeMap::new();
        let mut marks = Vec::new();
        for station in &report.list {
            let level = station.lpgm.clamp(0, 4) as u8;
            let known = self.legacy_stations.get(&station.id);
            let Some(at) = known.and_then(|s| s.at()).filter(|_| level > 0) else {
                continue;
            };
            let town = towns.entry(at.code).or_insert(level);
            *town = level.max(*town);
            let place = Coord {
                lon: at.lon,
                lat: at.lat,
            };
            marks.push((level, place));
        }
        self.lay(Scale::Lpgm, marks, towns, LPGM_SHOWN);
        self.focus();
    }

    /// Mark each place and colour each town by its level, for a while.
    fn lay(
        &mut self,
        scale: Scale,
        mut marks: Vec<(u8, Coord)>,
        towns: BTreeMap<u32, u8>,
        shown: Duration,
    ) {
        self.overlay.up = true;
        self.overlay.number += 1;
        let number = self.overlay.number;
        // The strongest first: it is the one kept where they collide.
        marks.sort_by_key(|(i, _)| std::cmp::Reverse(*i));
        self.resend_rts();
        self.paint_towns(scale, towns);
        self.view.map.overlay = Some(Arc::new(view::Overlay { scale, marks }));

        self.after(shown, move |e| {
            if !e.overlay.up || e.overlay.number != number {
                return;
            }
            e.overlay.up = false;
            e.view.map.overlay = None;
            e.resend_rts();
            e.focus();
            e.draw_estimate();
        });
    }
}
