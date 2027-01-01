//! The rts.v1 feed — ExpTech's realtime station stream and its v3 replay
//! archive — turned into the [`RtsFrame`] every RTS feature reads.
//!
//! rts.v1 carries each station's continuous intensity `i`, its peak `pga`, and
//! an `alert` flag, keyed by hex device id (the ids of static.core's station
//! list):
//!
//!   {"source":"core-tnn1","ts":1790487323000,
//!    "stations":{"117825C":{"i":-0.3,"pga":0.47,"alert":1}, …}}
//!
//! From this frame's stations whose `alert` is set — which the server does
//! only for a station taking part in an earthquake event it is tracking, so
//! nothing further is filtered — come:
//!
//!   boxes  per detection box, the highest intensity level among the alerting
//!          stations inside it;
//!   towns  per town, the highest level among its alerting stations, sorted
//!          highest first.
//!
//! Both describe this frame alone. The bottom-right ranking holds each town's
//! peak for 60 s; that is its own (rts.rs), and nothing else reads it.
//!
//! rts.v1 also lists the earthquakes the server is tracking, each for 240 s
//! after its origin, as `eq`: [[lat, lon, depth km, origin unix s], …].

use serde_json::{Map, Value};

use super::types::{
    as_f64, is_truthy, Coord, Reading, RtsFrame, Stations, TownLevel, TrackedQuake,
};
use super::{geo, level};

/// The server writes `"alert":1`; other clients have been lenient about 1 vs "1".
fn alerting(v: Option<&Value>) -> bool {
    match v {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s == "1",
        Some(Value::Number(n)) => n.as_f64() == Some(1.0),
        _ => false,
    }
}

/// `eq`, keeping only entries of four numbers.
fn quakes(v: Option<&Value>) -> Vec<TrackedQuake> {
    let list = v.and_then(Value::as_array);
    list.into_iter()
        .flatten()
        .filter_map(|e| {
            let at = |i: usize| e.get(i)?.as_f64();
            Some(TrackedQuake {
                lat: at(0)?,
                lon: at(1)?,
                depth: at(2)?,
                origin: at(3)?,
            })
        })
        .collect()
}

pub fn read(payload: &Map<String, Value>, known: &Stations) -> Option<RtsFrame> {
    let list = payload.get("stations")?.as_object()?;
    let mut frame = RtsFrame {
        time: payload.get("ts").map_or(0, |v| as_f64(v) as i64),
        quakes: quakes(payload.get("eq")),
        stations: Vec::with_capacity(list.len()),
        ..RtsFrame::default()
    };
    for (id, s) in list {
        let Some(i) = s.get("i").and_then(Value::as_f64) else {
            continue;
        };
        let alert = alerting(s.get("alert"));
        // pga is omitted until a station's first measurement; 0 adds nothing
        // to the maxima and level sums that read it.
        let pga = s.get("pga").and_then(Value::as_f64).unwrap_or(0.0);
        frame.stations.push((id.clone(), Reading { i, pga, alert }));
        if !alert {
            continue;
        }
        let Some(at) = known.get(id).and_then(|s| s.at()) else {
            continue;
        };
        let level = level::of(i);
        let place = Coord {
            lon: at.lon,
            lat: at.lat,
        };
        if let Some(id) = geo::box_of(place) {
            let seen = frame.boxes.entry(id).or_insert(level);
            *seen = level.max(*seen);
        }
        if geo::town_of(at.code).is_none() {
            continue;
        }
        match frame.towns.iter_mut().find(|t| t.code == at.code) {
            Some(town) => town.i = town.i.max(level),
            None => frame.towns.push(TownLevel {
                code: at.code,
                i: level,
            }),
        }
    }
    frame.towns.sort_by_key(|t| std::cmp::Reverse(t.i));
    Some(frame)
}

/// A frame as the app itself holds it, which is how a file replay records one:
///
///   {"station":{"117825C":{"i":…,"pga":…,"alert":…}}, "box":{"12":3},
///    "int":[{"code":970,"i":4}], "time":…, "eq":[…]}
pub fn read_recorded(frame: &Value) -> Option<RtsFrame> {
    let map = frame.as_object()?;
    let number = |v: &Value, key: &str| v.get(key).map_or(0.0, as_f64);
    let level = |i: f64| i.clamp(0.0, 9.0) as u8;
    let stations = map.get("station").and_then(Value::as_object);
    let boxes = map.get("box").and_then(Value::as_object);
    let towns = map.get("int").and_then(Value::as_array);
    let mut frame = RtsFrame {
        stations: stations
            .into_iter()
            .flatten()
            .map(|(id, s)| {
                let reading = Reading {
                    i: number(s, "i"),
                    pga: number(s, "pga"),
                    alert: s.get("alert").is_some_and(is_truthy),
                };
                (id.clone(), reading)
            })
            .collect(),
        boxes: boxes
            .into_iter()
            .flatten()
            .filter_map(|(id, i)| Some((id.parse().ok()?, level(as_f64(i)))))
            .collect(),
        towns: towns
            .into_iter()
            .flatten()
            .map(|t| TownLevel {
                code: number(t, "code") as u32,
                i: level(number(t, "i")),
            })
            .collect(),
        time: map.get("time").map_or(0, |v| as_f64(v) as i64),
        quakes: quakes(map.get("eq")),
    };
    frame.towns.sort_by_key(|t| std::cmp::Reverse(t.i));
    Some(frame)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::types::{Station, StationInfo};

    #[test]
    fn alerting_stations_make_the_boxes_and_the_towns() {
        let town = &geo::cities()[0].towns[0];
        let near = &geo::cities()[0].towns[1];
        let stand = |t: &geo::Town| Station {
            info: vec![StationInfo {
                code: t.code,
                lat: t.at.lat,
                lon: t.at.lon,
            }],
            ..Station::default()
        };
        let known: Stations = [
            ("A".to_string(), stand(town)),
            ("B".to_string(), stand(town)),
            ("C".to_string(), stand(near)),
            ("D".to_string(), stand(near)),
        ]
        .into();
        let payload = serde_json::json!({
            "ts": 5000,
            "stations": {
                "A": {"i": 1.2, "pga": 3, "alert": 1},
                "B": {"i": 2.6, "alert": "1"},
                "C": {"i": 3.9, "pga": 1, "alert": true},
                "D": {"i": 6.9, "pga": 1},
                "unknown": {"i": 5.0, "pga": 1, "alert": 1},
                "broken": {"pga": 1},
            },
            "eq": [[23.9, 121.6, 10, 5], [1, 2, 3], "x"],
        });
        let frame = read(payload.as_object().unwrap(), &known).unwrap();
        assert_eq!(frame.stations.len(), 5);
        let towns: Vec<(u32, u8)> = frame.towns.iter().map(|t| (t.code, t.i)).collect();
        assert_eq!(towns, [(near.code, 4), (town.code, 3)]);
        assert_eq!(frame.quakes.len(), 1);
        assert_eq!(frame.boxes.values().max(), Some(&4));
        assert!(read(&Map::new(), &known).is_none());
    }

    #[test]
    fn a_recorded_frame_reads_back() {
        let frame = serde_json::json!({
            "station": {"A": {"i": 2.4, "pga": 9.5, "pgv": 1, "I": 0, "alert": true}},
            "box": {"12": 3}, "int": [{"code": 100, "i": 1}, {"code": 200, "i": 3}],
            "time": 1790000000000i64,
        });
        let frame = read_recorded(&frame).unwrap();
        assert_eq!(frame.time, 1_790_000_000_000);
        assert!(frame.stations[0].1.alert);
        assert_eq!((frame.boxes[&12], frame.towns[0].code), (3, 200));
        assert!(read_recorded(&Value::Null).is_none());
    }
}
