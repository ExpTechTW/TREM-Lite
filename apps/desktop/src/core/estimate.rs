//! The intensity each active EEW is expected to bring, coloured over the towns.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::Instant;

use super::event::Event;
use super::types::{Area, Eew};
use super::view::{Scale, Towns};
use super::{geo, level, Engine};
use crate::logging::fmt_dur;
use crate::math::{eew_area_intensity, AreaEntry};
use crate::rt;

/// From this level (5弱) a town's city is warned about.
const WARN_LEVEL: u8 = 5;

#[derive(Default)]
pub struct Estimate {
    /// The level of each town, by EEW.
    areas: HashMap<String, BTreeMap<u32, u8>>,
    /// The cities already warned about in this episode.
    warned: Vec<&'static str>,
}

/// The model's level for each town, raised where the EEW itself says more.
fn levels(area: &HashMap<u32, AreaEntry>, reported: &Area) -> BTreeMap<u32, u8> {
    let mut towns: BTreeMap<u32, u8> = area.iter().map(|(&code, a)| (code, a.level)).collect();
    for (&level, codes) in reported {
        for code in codes {
            if let Some(town) = towns.get_mut(code) {
                *town = level.min(9).max(*town);
            }
        }
    }
    towns
}

/// The model's answer in a line of the log: how many towns feel it, and the
/// eight strongest.
fn summary(area: &HashMap<u32, AreaEntry>, max: u8) -> String {
    let mut felt: Vec<_> = area.iter().filter(|(_, a)| a.level > 0).collect();
    felt.sort_by(|(_, a), (_, b)| b.level.cmp(&a.level).then(a.dist.total_cmp(&b.dist)));
    let name = |(code, a): &(&u32, &AreaEntry)| {
        let place = geo::town_of(**code).map_or_else(|| code.to_string(), |p| p.name());
        format!("{place} {}", level::label(a.level.into()))
    };
    let top: Vec<String> = felt.iter().take(8).map(name).collect();
    let top = if top.is_empty() {
        "無".to_string()
    } else {
        top.join("、")
    };
    format!(
        "{} 個鄉鎮有感，最大 {}｜{top}",
        felt.len(),
        level::label(max.into())
    )
}

impl Engine {
    pub(super) fn estimate_on(&mut self, event: &Event) {
        match event {
            Event::EewRelease(eew) | Event::EewUpdate(eew) => self.update_estimate(eew),
            Event::EewEnd(eew) => {
                self.estimate.areas.remove(&eew.id);
                // The episode is over: a city warned about for this EEW can be
                // again for the next.
                self.estimate.warned.clear();
                self.draw_estimate();
            }
            Event::ModeReset => self.estimate = Estimate::default(),
            _ => {}
        }
    }

    fn update_estimate(&mut self, eew: &Eew) {
        let started = Instant::now();
        let (id, serial) = (eew.id.clone(), eew.serial);
        let eq = eew.eq.clone();
        let which = format!("預警 {id} 第 {serial} 報");
        let (lat, lon, depth, mag) = (eq.lat, eq.lon, eq.depth, eq.mag);
        let model = rt::spawn_blocking(move || eew_area_intensity(lat, lon, depth, mag));
        self.then(model, move |e, answer| {
            let area = match answer.map_err(|e| e.to_string()).and_then(|a| a) {
                Ok(answer) => answer.area,
                Err(why) => {
                    log::warn!("{which} 的預估震度算不出來，地圖不上色：{why}");
                    return;
                }
            };
            // The answer can come after an update, an end or a switch to a replay.
            if !(e.active.eews.iter()).any(|x| x.id == id && x.serial == serial && !x.ended) {
                log::debug!("{which} 的預估震度算完時，這一報已被更新或結束，丟棄");
                return;
            }
            let towns = levels(&area, &eq.area);
            let max = towns.values().copied().max().unwrap_or(0);
            log::info!(
                "{which} 預估震度：{}｜計算 {}",
                summary(&area, max),
                fmt_dur(started.elapsed())
            );
            e.estimate.areas.insert(id, towns);
            e.draw_estimate();
        });
    }

    /// Colour the towns — not while a measured report covers them — and warn
    /// of the cities among them.
    pub(super) fn draw_estimate(&mut self) {
        // Only an EEW still held as active may colour the towns. An area left
        // by one whose end never reached here would otherwise keep them painted
        // for as long as the app ran, with the box already saying no warning
        // is up.
        let Self {
            estimate, active, ..
        } = self;
        estimate
            .areas
            .retain(|id, _| active.eews.iter().any(|e| e.id == *id));
        // Under several EEWs a town takes the strongest.
        let mut levels: BTreeMap<u32, u8> = BTreeMap::new();
        for (&code, &i) in estimate.areas.values().flatten() {
            let town = levels.entry(code).or_insert(i);
            *town = i.max(*town);
        }
        self.view.map.expected = levels.values().copied().max().unwrap_or(0);
        if self.overlay.shown() {
            return;
        }
        self.warn_cities(&levels);
        self.paint_towns(Scale::Intensity, levels);
    }

    pub(super) fn paint_towns(&mut self, scale: Scale, levels: BTreeMap<u32, u8>) {
        self.view.map.towns = Arc::new(Towns { scale, levels });
    }

    /// Announce the cities with a town at [`WARN_LEVEL`], when one is new.
    fn warn_cities(&mut self, levels: &BTreeMap<u32, u8>) {
        let codes: Vec<u32> = levels
            .iter()
            .filter(|(_, &i)| i >= WARN_LEVEL)
            .map(|(&code, _)| code)
            .collect();
        let cities = geo::cities_of(&codes);
        let new = |c: &&'static str| !self.estimate.warned.contains(c);
        let new: Vec<&'static str> = cities.iter().copied().filter(new).collect();
        if !new.is_empty() {
            self.estimate.warned.extend(new);
            self.emit(Event::NewAreaAlert(cities));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_warnings_own_area_only_raises() {
        let area: HashMap<u32, AreaEntry> = [(100, 3), (200, 5), (300, 0)]
            .into_iter()
            .map(|(code, level)| (code, AreaEntry { dist: 1.0, level }))
            .collect();
        let reported: Area = [(4, vec![100, 200, 999])].into();
        let towns = levels(&area, &reported);
        assert_eq!(towns, [(100, 4), (200, 5), (300, 0)].into());
    }
}
