//! Station metadata. Two lists, because two station networks are in use:
//!
//! * static.core's resource/station — the hex device ids (e.g. 117825C) that
//!   the rts.v1 stream and its v3 replay report: `Engine::stations`.
//! * api/v1/trem/station — the decimal ids (e.g. 6732340) of the older
//!   network, which the lpgm (long-period ground motion) reports still use:
//!   `Engine::legacy_stations`.
//!
//! The two share no ids, so neither can stand in for the other.

use std::sync::Arc;
use std::time::Duration;

use super::event::Event;
use super::types::{Station, StationInfo, Stations};
use super::{geo, store, Engine};
use crate::{config, http};

/// How often each list is fetched; at start too.
const REFRESH: Duration = Duration::from_secs(300);
const TIMEOUT_MS: u64 = 3_500;

#[derive(Clone, Copy)]
enum List {
    Current,
    Legacy,
}

impl List {
    fn name(self) -> &'static str {
        match self {
            Self::Current => "測站清單",
            Self::Legacy => "舊版測站清單",
        }
    }

    fn url(self) -> &'static str {
        match self {
            Self::Current => "https://static.core.exptech.dev/resource/station",
            // The one server contacted by its own name, for the data of the
            // older station network, which nothing else has: api-2 and the
            // lb/core nodes answer 404 for it.
            Self::Legacy => "https://api-1.exptech.dev/api/v1/trem/station",
        }
    }

    fn kept(self) -> &'static str {
        match self {
            Self::Current => "stations",
            Self::Legacy => "stations-legacy",
        }
    }

    fn parse(self, text: &str) -> Result<Stations, String> {
        match self {
            Self::Current => Ok(parse_csv(text)),
            Self::Legacy => serde_json::from_str(text).map_err(|e| e.to_string()),
        }
    }
}

/// The CSV at static.core/resource/station (served as application/json). Its
/// columns are found by header rather than by position:
///
///   loc_code,id,lat,lon,floor,code,net,time,work
fn parse_csv(text: &str) -> Stations {
    let mut lines = text.trim().lines();
    let header: Vec<&str> = lines
        .next()
        .unwrap_or_default()
        .split(',')
        .map(str::trim)
        .collect();
    let col = |name: &str| header.iter().position(|c| *c == name);
    let (Some(id), Some(lat), Some(lon), Some(code)) =
        (col("id"), col("lat"), col("lon"), col("code"))
    else {
        return Stations::new();
    };
    let (net, work) = (col("net"), col("work"));
    lines
        .filter_map(|line| {
            let cells: Vec<&str> = line.split(',').map(str::trim).collect();
            let number = |i: usize| cells.get(i)?.parse::<f64>().ok().filter(|n| n.is_finite());
            let id = cells.get(id).filter(|id| !id.is_empty())?;
            let info = StationInfo {
                code: number(code).unwrap_or(0.0) as u32,
                lat: number(lat)?,
                lon: number(lon)?,
            };
            let station = Station {
                info: vec![info],
                net: net.and_then(|i| cells.get(i)).map(|s| s.to_string()),
                work: work.and_then(|i| cells.get(i)).map(|s| *s == "1"),
            };
            Some((id.to_string(), station))
        })
        .collect()
}

/// The list as the last run had it.
fn kept(list: List) -> Arc<Stations> {
    Arc::new(store::load(list.kept()).unwrap_or_default())
}

impl Engine {
    pub(super) fn stations_start(&mut self) {
        self.stations = kept(List::Current);
        self.legacy_stations = kept(List::Legacy);
        self.keep_fresh(List::Current, String::new());
        self.keep_fresh(List::Legacy, String::new());
    }

    /// Fetch a list now and every [`REFRESH`]. The HTTP layer revalidates it
    /// with its ETag and retries a failure, so an unchanged list is a 304
    /// whose bytes match the last ones, and nothing more happens. A failed,
    /// empty or unreadable answer never replaces the list in hand; the next
    /// round tries again.
    fn keep_fresh(&mut self, list: List, mut last: String) {
        let request = http::request(list.url(), http::Options::timeout_ms(TIMEOUT_MS));
        self.then(request, move |e, answer| {
            let name = list.name();
            match answer {
                Err(why) => {
                    log::warn!(target: "station", "{name} 取得失敗，沿用現有的：{why}");
                }
                Ok(answer) if !answer.ok() => {
                    let status = answer.status;
                    log::warn!(target: "station", "{name} 取得失敗（HTTP {status}），沿用現有的");
                }
                Ok(answer) => {
                    let text = answer.text();
                    if text != last {
                        match list.parse(&text) {
                            Err(why) => {
                                log::warn!(target: "station", "{name} 解析失敗，沿用現有的：{why}");
                            }
                            Ok(stations) if stations.is_empty() => {
                                log::warn!(target: "station", "{name} 上游回空表，沿用現有的");
                            }
                            Ok(stations) => {
                                last = text;
                                e.take_stations(list, stations);
                            }
                        }
                    }
                }
            }
            e.after(REFRESH, move |e| e.keep_fresh(list, last));
        });
    }

    fn take_stations(&mut self, list: List, stations: Stations) {
        log::info!(target: "station", "{} 更新：{} 站", list.name(), stations.len());
        store::save(list.kept(), &stations);
        match list {
            List::Current => self.stations = Arc::new(stations),
            List::Legacy => self.legacy_stations = Arc::new(stations),
        }
        self.migrate_station();
        // The first list ever: whatever is on the map waited for it.
        self.emit(Event::Rts);
    }

    /// The chosen realtime station, once written as a decimal id of the older
    /// network, becomes the nearest station of the new one. Needs both lists:
    /// the old id's position comes from the legacy list.
    fn migrate_station(&mut self) {
        let chosen = self.config.station();
        if self.stations.is_empty() || self.stations.contains_key(&chosen) {
            return;
        }
        // Else wait for the legacy list, or it is an id neither list knows.
        let Some(old) = self.legacy_stations.get(&chosen).and_then(Station::at) else {
            return;
        };
        let near = self.stations.iter().filter_map(|(id, s)| {
            let at = s.at()?;
            Some((geo::distance(old.lat, old.lon, at.lat, at.lon), id))
        });
        let Some((km, id)) = near.min_by(|a, b| a.0.total_cmp(&b.0)) else {
            return;
        };
        log::info!(target: "station", "我的測站 {chosen} 不在新的測站清單裡，改用最近的 {id}（相距 {km:.1} km）");
        let mut next = (*self.config).clone();
        next.set_station(id);
        if config::save(next) {
            self.set_config(config::get());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_csv_is_read_by_its_header() {
        let list = parse_csv(
            "loc_code,id,lat,lon,floor,code,net,time,work\r\nx,117825C,24.5,121.5,1,970,MS,0,1\n\
             y,BAD,abc,121,1,970,MS,0,1\n,,24,121,1,970,MS,0,1\nz,2,23.0,120.0,1,,SE,0,0\n",
        );
        assert_eq!(list.len(), 2);
        let s = &list["117825C"];
        assert_eq!(s.at().unwrap().code, 970);
        assert_eq!((s.net.as_deref(), s.work), (Some("MS"), Some(true)));
        assert_eq!(list["2"].work, Some(false));
        assert!(parse_csv("<html>").is_empty() && parse_csv("").is_empty());
    }
}
