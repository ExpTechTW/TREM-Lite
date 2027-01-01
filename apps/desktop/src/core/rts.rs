//! The real-time station frames: the station dots, the trigger's sounds and
//! ranking, and what the map shows while no earthquake holds it.

use std::collections::HashMap;
use std::sync::Arc;

use super::event::Event;
use super::types::{Coord, Mode, RtsFrame, TownLevel};
use super::view::{Dot, StationReadout};
use super::{geo, level, Engine};
use crate::config::IdleMap;

/// A second trigger this soon after the last means the readings are unstable.
const UNSTABLE_MS: i64 = 300_000;

/// The dots' colours, one per 0.1 from −3.0 to 7.0: rts-image-go's
/// resource/color.json.
pub const PALETTE: [u32; 101] = [
    0x0000cd, 0x0007d1, 0x000ed6, 0x0015da, 0x001cdf, 0x0024e3, 0x002be7, 0x0032ec, 0x0039f0,
    0x0040f5, 0x0048fa, 0x0055ee, 0x0063e3, 0x0070d8, 0x007ecd, 0x008cc2, 0x0099b7, 0x00a7ac,
    0x00b4a1, 0x00c296, 0x00d08b, 0x06d482, 0x0cd879, 0x12dc71, 0x19e068, 0x1fe460, 0x25e958,
    0x2ced4f, 0x32f147, 0x38f53e, 0x3ffa36, 0x4bfa31, 0x58fa2d, 0x64fb29, 0x71fb25, 0x7dfc21,
    0x8afc1c, 0x97fd18, 0xa3fd14, 0xb0fe10, 0xbdff0c, 0xc3fe0a, 0xcafe09, 0xd0fe08, 0xd7fe07,
    0xdeff05, 0xe4fe04, 0xebff03, 0xf1fe02, 0xf8ff01, 0xffff00, 0xfefb00, 0xfef800, 0xfef400,
    0xfef100, 0xffee00, 0xfeea00, 0xffe700, 0xfee300, 0xffe000, 0xffdd00, 0xfed500, 0xfecd00,
    0xfec500, 0xfebe00, 0xffb600, 0xfeae00, 0xffa700, 0xfe9f00, 0xff9700, 0xff9000, 0xfe8800,
    0xfe8000, 0xfe7900, 0xfe7100, 0xff6a00, 0xfe6200, 0xff5a00, 0xfe5300, 0xff4b00, 0xff4400,
    0xfe3d00, 0xfd3600, 0xfc2f00, 0xfb2800, 0xfa2100, 0xf91b00, 0xf81400, 0xf70d00, 0xf60600,
    0xf50000, 0xee0000, 0xe60000, 0xdf0000, 0xd70000, 0xd00000, 0xc80000, 0xc00000, 0xb90000,
    0xb10000, 0xaa0000,
];

/// Index into [`PALETTE`] for a measured intensity, as rts-image-go colours
/// it: `i` moves onto the table's own scale — ≤ 0 is −3, 0…1 is −3…0, 1…7 is
/// 0…7 — and is rounded half away from zero to a tenth. Every quiet station
/// lands on the same blue, so noise below 0 is not a new picture.
fn color(i: f64) -> u8 {
    let scale = if i <= 0.0 {
        -3.0
    } else if i <= 1.0 {
        -3.0 + 3.0 * i
    } else {
        7.0 * (i - 1.0) / 6.0
    };
    ((scale * 10.0).round() + 30.0).clamp(0.0, 100.0) as u8
}

/// The shake level — rts-image-go's ShakeLevel (internal/intensity/
/// shakelevel.go, shared with palert-core): an earthquake's impact, range ×
/// severity, from each station's 計測震度, whatever the station density.
///
/// Stations are binned into a 0.05° grid (about 5.5 km); each cell keeps its
/// strongest intensity, and every cell above 計測震度 0 adds I^1.5. The sum
/// is scaled by 1.4, so quiet times score 0 and a quake felt island-wide about
/// 2000. A dense city thus scores no more than a sparsely instrumented county
/// shaking just as hard.
///
/// `i` is the rts.v1 feed's, which is not floored at 0: sub-felt noise is
/// negative and adds nothing.
#[derive(Default)]
struct ShakeGrid(HashMap<(i32, i32), f64>);

impl ShakeGrid {
    fn add(&mut self, at: Coord, i: f64) {
        const CELL: f64 = 0.05;
        if i > 0.0 {
            let key = (
                (at.lon / CELL).floor() as i32,
                (at.lat / CELL).floor() as i32,
            );
            let cell = self.0.entry(key).or_insert(i);
            *cell = cell.max(i);
        }
    }

    fn level(&self) -> i64 {
        // In a fixed order: a sum of floats depends on it.
        let mut cells: Vec<f64> = self.0.values().copied().collect();
        cells.sort_by(f64::total_cmp);
        (1.4 * cells.iter().map(|i| i.powf(1.5)).sum::<f64>()).round() as i64
    }
}

/// The bottom-right ranking's memory: each town's highest level over the last
/// 60 s, so a town that shook stays on the list after its stations calm down.
/// Only that ranking reads it — the maximum intensity and the trigger box take
/// each frame's towns as they come.
#[derive(Default)]
struct TownPeaks(Vec<(u32, Vec<(i64, u8)>)>);

impl TownPeaks {
    /// Adds one frame's levels at `now`; returns every town's peak in the window.
    fn update(&mut self, frame: &[TownLevel], now: i64) -> Vec<TownLevel> {
        const WINDOW_MS: i64 = 60_000;
        for town in frame {
            match self.0.iter_mut().find(|(code, _)| *code == town.code) {
                Some((_, samples)) => samples.push((now, town.i)),
                None => self.0.push((town.code, vec![(now, town.i)])),
            }
        }
        self.0.retain_mut(|(_, samples)| {
            // `at <= now` also drops what a jump back in time left in the future.
            samples.retain(|&(at, _)| at <= now && now - at < WINDOW_MS);
            !samples.is_empty()
        });
        self.0
            .iter()
            .map(|(code, samples)| TownLevel {
                code: *code,
                i: samples.iter().map(|s| s.1).max().unwrap_or(0),
            })
            .collect()
    }
}

/// Only the strongest band: all from 4 when there is one, else all from 2, else all.
fn strongest_band(towns: &[TownLevel]) -> Vec<TownLevel> {
    let floor = match towns.first().map_or(0, |t| t.i) {
        4.. => 4,
        2.. => 2,
        _ => 0,
    };
    towns.iter().filter(|t| t.i >= floor).copied().collect()
}

/// Up to `limit` towns by name; more than that, the strongest level of each
/// city instead.
fn rank_places(towns: &[TownLevel], limit: usize) -> Vec<(u8, String)> {
    if towns.len() <= limit {
        let name = |t: &TownLevel| geo::town_of(t.code).map_or_else(String::new, |p| p.name());
        return towns.iter().map(|t| (t.i, name(t))).collect();
    }
    let mut cities: Vec<(u8, String)> = Vec::new();
    for town in towns {
        let Some(place) = geo::town_of(town.code) else {
            continue;
        };
        match cities.iter_mut().find(|(_, city)| city == place.city) {
            Some((i, _)) => *i = town.i.max(*i),
            None => cities.push((town.i, place.city.to_string())),
        }
    }
    cities.sort_by_key(|(i, _)| std::cmp::Reverse(*i));
    cities.truncate(limit);
    cities
}

#[derive(Default)]
pub struct Rts {
    peaks: TownPeaks,
    /// When the readings were last found unstable, ms; 0 for never.
    unstable_at: i64,
    /// The places of the last trigger, for the EEW card.
    pub trigger: (u8, Vec<String>),
}

impl Engine {
    pub(super) fn rts_on(&mut self, event: &Event) {
        match event {
            Event::ModeReset => {
                self.rts = Rts::default();
                self.alert_sound = Default::default();
                let panel = &mut self.view.panel;
                panel.station = None;
                panel.ranking.clear();
                (panel.shake_level, panel.triggered, panel.max_level) = (0, 0, 0);
                (panel.max_pga, panel.max_pga_level) = (0.0, 0);
                panel.unstable = false;
            }
            Event::Rts => self.frame(),
            _ => {}
        }
    }

    /// Send the last station frame round again: what else holds the map has
    /// changed.
    pub(super) fn resend_rts(&mut self) {
        self.emit(Event::Rts);
    }

    fn frame(&mut self) {
        let rts = self.active.rts.clone();
        // A frame without a single station reading is ignored.
        if self.stations.is_empty() || rts.as_ref().is_some_and(|r| r.stations.is_empty()) {
            return;
        }
        let dots = match &rts {
            Some(rts) => self.read_stations(rts),
            None => {
                self.active.triggered.clear();
                let panel = &mut self.view.panel;
                (panel.max_pga, panel.max_pga_level) = (0.0, 0);
                (panel.shake_level, panel.triggered) = (0, 0);
                Vec::new()
            }
        };
        self.draw_frame(rts.is_some(), dots);
        self.rank_frame(rts.as_deref());
        let since = rts.map_or(0, |r| r.time) - self.rts.unstable_at;
        self.view.panel.unstable = self.rts.unstable_at != 0 && since < UNSTABLE_MS;
    }

    /// Read every station of a frame once: its dot, the alert's sounds, and
    /// what they add up to.
    fn read_stations(&mut self, rts: &RtsFrame) -> Vec<Dot> {
        let alert = !rts.boxes.is_empty();
        self.track_alert(alert, rts.time);

        let own = self.config.station();
        let eew_active = !self.active.eews.is_empty();
        // An intensity or long-period report draws its own markers over the dots.
        let overlay = self.overlay.shown();
        let stations = self.stations.clone();

        let mut dots = Vec::with_capacity(rts.stations.len());
        let mut triggered = Vec::new();
        let mut shake = ShakeGrid::default();
        let mut count = 0;
        let mut pga = 0.0_f64;
        let mut alert_pga = -1.0_f64;
        let mut alert_level = -1;

        for (id, reading) in &rts.stations {
            let Some(info) = stations.get(id).and_then(|s| s.at()) else {
                continue;
            };
            let at = Coord {
                lon: info.lon,
                lat: info.lat,
            };
            pga = pga.max(reading.pga);
            count += usize::from(reading.alert);
            shake.add(at, reading.i);

            if *id == own {
                self.view.panel.station = Some(StationReadout {
                    place: geo::town_of(info.code).map_or_else(String::new, |p| p.name()),
                    i: reading.i,
                    pga: reading.pga,
                });
            }

            if alert && reading.alert {
                let level = level::of(reading.i);
                dots.push(if !overlay && (level > 0 || eew_active) {
                    Dot::Triggered { level, at }
                } else {
                    Dot::Quiet {
                        color: color(level.into()),
                        at,
                    }
                });
                triggered.push(at);
                alert_pga = alert_pga.max(reading.pga);
                alert_level = alert_level.max(level.into());
                let raised = self.alert_sound.raise(pga, level.into());
                raised.into_iter().flatten().for_each(|e| self.emit(e));
            } else if !eew_active {
                dots.push(Dot::Quiet {
                    color: color(reading.i),
                    at,
                });
            }
        }
        self.alert_sound.settle(alert_pga, alert_level);

        self.active.triggered = triggered;
        let panel = &mut self.view.panel;
        panel.triggered = count;
        panel.shake_level = shake.level();
        panel.max_pga = pga;
        panel.max_pga_level = if alert && pga >= 5.0 {
            level::of(2.0 * pga.log10() + 0.7)
        } else {
            0
        };
        dots
    }

    /// Follow the alert across frames: whether it is on, when it was last, and
    /// its sounds' memory.
    fn track_alert(&mut self, alert: bool, time: i64) {
        let last = self.active.last_rts_alert;
        if alert {
            if !self.active.rts_alert && last != 0 && time - last < UNSTABLE_MS {
                self.rts.unstable_at = time;
            }
            self.active.last_rts_alert = time;
        } else {
            self.alert_sound = Default::default();
        }
        self.active.rts_alert = alert;
    }

    /// Settle what the map shows: the stations, or while nothing holds it
    /// perhaps the latest report.
    fn draw_frame(&mut self, frame: bool, dots: Vec<Dot>) {
        let live = self.mode == Mode::Live;
        let idle = self.idle();

        // No stations while live — a lost connection, or just back from a
        // replay — keeps the last dots when idle shows stations.
        let dots = match (frame, idle) {
            (true, Some(IdleMap::Report)) => Some(Vec::new()),
            (false, Some(IdleMap::Rts)) if live => None,
            _ => Some(dots),
        };
        if let Some(dots) = dots.filter(|dots| *dots != *self.view.map.dots) {
            self.view.map.dots = Arc::new(dots);
        }

        // …and otherwise falls back to the report, whatever holds the map, or
        // the replay's markers would leave with nothing in their place.
        let report = if frame {
            idle == Some(IdleMap::Report)
        } else {
            live && idle != Some(IdleMap::Rts)
        };
        if report {
            self.draw_last_report();
        } else if frame || live {
            self.view.map.report = None;
        }
    }

    /// The places being shaken: this frame's for the trigger box, 60 s of peaks
    /// for the ranking.
    fn rank_frame(&mut self, rts: Option<&RtsFrame>) {
        let towns = rts.map_or(&[][..], |r| &r.towns);
        // A frame without data (a lost connection, a mode boundary) leaves the
        // ranking as it was.
        if let Some(rts) = rts {
            let peaks = self.rts.peaks.update(towns, rts.time);
            let mut rows = rank_places(&peaks, 6);
            rows.sort_by_key(|(i, _)| std::cmp::Reverse(*i));
            self.view.panel.ranking = rows;
        }
        let max = towns.first().map_or(0, |t| t.i);
        if towns.is_empty() {
            self.rts.trigger.1.clear();
        } else {
            let places = rank_places(&strongest_band(towns), 8);
            self.rts.trigger = (max, places.into_iter().map(|p| p.1).collect());
            self.refresh_eew_box();
        }
        self.view.panel.max_level = max;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quiet_stations_share_one_blue_and_the_scale_ends_at_seven() {
        assert_eq!((color(-1.5), color(0.0)), (0, 0));
        assert_eq!((color(1.0), color(7.0), color(9.0)), (30, 100, 100));
        assert_eq!(color(0.5), 15);
    }

    #[test]
    fn a_cell_counts_its_strongest_station_once() {
        let mut grid = ShakeGrid::default();
        let at = Coord {
            lon: 121.51,
            lat: 25.01,
        };
        grid.add(at, -0.4);
        assert_eq!(grid.level(), 0);
        grid.add(at, 1.0);
        grid.add(at, 4.0);
        assert_eq!(grid.level(), 11); // 1.4 × 4^1.5
        grid.add(Coord { lon: 120.0, ..at }, 4.0);
        assert_eq!(grid.level(), 22);
    }

    #[test]
    fn a_towns_peak_lasts_a_minute() {
        let mut peaks = TownPeaks::default();
        let town = |i| TownLevel { code: 100, i };
        assert_eq!(peaks.update(&[town(3)], 1_000), [town(3)]);
        assert_eq!(peaks.update(&[town(1)], 30_000), [town(3)]);
        assert_eq!(peaks.update(&[], 61_000), [town(1)]);
        assert_eq!(peaks.update(&[], 90_000), []);
        // A jump back in time leaves nothing from the future.
        peaks.update(&[town(5)], 90_000);
        assert_eq!(peaks.update(&[], 1_000), []);
    }

    #[test]
    fn many_towns_are_named_by_their_cities() {
        let towns: Vec<TownLevel> = geo::cities()
            .iter()
            .take(3)
            .flat_map(|c| &c.towns[..3])
            .enumerate()
            .map(|(n, t)| TownLevel {
                code: t.code,
                i: 1 + (n / 3) as u8,
            })
            .collect();
        assert_eq!(rank_places(&towns, 9).len(), 9);
        let cities = rank_places(&towns, 6);
        assert_eq!(cities.iter().map(|c| c.0).collect::<Vec<_>>(), [3, 2, 1]);
        assert_eq!(cities[2].1, geo::cities()[0].name);

        let mut sorted = towns.clone();
        sorted.reverse();
        assert_eq!(strongest_band(&sorted).len(), 6); // 3 and 2, not 1
    }
}
