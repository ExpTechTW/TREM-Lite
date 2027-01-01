//! The domain's types, read leniently from ExpTech's JSON: a field that is
//! missing or of another type takes its zero rather than failing the message
//! it came in.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

/// A place on the map, degrees.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Coord {
    pub lon: f64,
    pub lat: f64,
}

/// Which of the feeds drives the app.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Mode {
    /// The SSE stream.
    #[default]
    Live,
    /// A report's replay: the HTTP archives, polled at its clock.
    Report,
    /// Recorded frames in the replay folder.
    File,
}

impl Mode {
    pub fn replaying(self) -> bool {
        self != Mode::Live
    }

    pub fn name(self) -> &'static str {
        match self {
            Mode::Live => "即時",
            Mode::Report => "報告重播",
            Mode::File => "檔案重播",
        }
    }
}

fn number<'de, D: Deserializer<'de>>(d: D) -> Result<f64, D::Error> {
    Ok(as_f64(&Value::deserialize(d)?))
}

fn integer<'de, D: Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    Ok(as_f64(&Value::deserialize(d)?) as i64)
}

fn text<'de, D: Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    Ok(match Value::deserialize(d)? {
        Value::String(s) => s,
        Value::Null => String::new(),
        other => other.to_string(),
    })
}

fn truthy<'de, D: Deserializer<'de>>(d: D) -> Result<bool, D::Error> {
    Ok(is_truthy(&Value::deserialize(d)?))
}

/// A JSON number, or one written as a string; 0 for anything else.
pub fn as_f64(v: &Value) -> f64 {
    match v {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        Value::Bool(b) => f64::from(u8::from(*b)),
        _ => 0.0,
    }
}

pub fn is_truthy(v: &Value) -> bool {
    match v {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_f64().is_some_and(|n| n != 0.0),
        Value::String(s) => !s.is_empty(),
        Value::Null => false,
        _ => true,
    }
}

/// Town codes by level: `{ "5": [970], "4": [972] }`. A level's key is a
/// string in JSON.
pub type Area = BTreeMap<u8, Vec<u32>>;

pub fn read_area(v: &Value) -> Area {
    let Some(map) = v.as_object() else {
        return Area::new();
    };
    map.iter()
        .filter_map(|(level, codes)| {
            let codes = codes.as_array()?;
            let codes = codes.iter().filter_map(|c| c.as_u64().map(|c| c as u32));
            Some((level.parse().ok()?, codes.collect()))
        })
        .collect()
}

fn area<'de, D: Deserializer<'de>>(d: D) -> Result<Area, D::Error> {
    Ok(read_area(&Value::deserialize(d)?))
}

/// An EEW's earthquake.
#[derive(Clone, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Quake {
    #[serde(deserialize_with = "number")]
    pub lat: f64,
    #[serde(deserialize_with = "number")]
    pub lon: f64,
    #[serde(deserialize_with = "number")]
    pub depth: f64,
    #[serde(deserialize_with = "number")]
    pub mag: f64,
    #[serde(deserialize_with = "integer")]
    pub max: i64,
    #[serde(deserialize_with = "text")]
    pub loc: String,
    /// Origin time, ms.
    #[serde(deserialize_with = "integer")]
    pub time: i64,
    #[serde(deserialize_with = "area")]
    pub area: Area,
}

/// What an EEW's `status` says.
pub mod eew_status {
    pub const ALERT: i64 = 1;
    pub const CANCEL: i64 = 3;
}

#[derive(Clone, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Eew {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "text")]
    pub author: String,
    #[serde(deserialize_with = "integer")]
    pub serial: i64,
    /// 0 a warning, 1 an alert, 3 cancelled ([`eew_status`]).
    #[serde(deserialize_with = "integer")]
    pub status: i64,
    #[serde(rename = "final", deserialize_with = "truthy")]
    pub last: bool,
    pub eq: Quake,
    /// When it was issued, ms.
    #[serde(deserialize_with = "integer")]
    pub time: i64,
    #[serde(rename = "EewEnd", deserialize_with = "truthy")]
    pub ended: bool,
    /// When the cancellation came, on the app's clock.
    #[serde(skip)]
    pub cancelled_at: i64,
}

impl Eew {
    pub fn cancelled(&self) -> bool {
        self.status == eew_status::CANCEL
    }

    pub fn alert(&self) -> bool {
        self.status == eew_status::ALERT
    }
}

/// The EEWs of a JSON array; an entry that is no object is left out.
pub fn read_eews(v: &Value) -> Vec<Eew> {
    let Some(list) = v.as_array() else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|e| Eew::deserialize(e).ok())
        .collect()
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Reading {
    /// The continuous intensity.
    pub i: f64,
    pub pga: f64,
    pub alert: bool,
}

/// One earthquake the station feed tracks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TrackedQuake {
    pub lat: f64,
    pub lon: f64,
    pub depth: f64,
    /// Origin, unix seconds.
    pub origin: f64,
}

/// A town's level.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TownLevel {
    pub code: u32,
    pub i: u8,
}

/// A frame of station readings (rts_frame.rs).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RtsFrame {
    /// In the feed's order: the alert's sounds follow it.
    pub stations: Vec<(String, Reading)>,
    /// The detection boxes in alert, by id, with their level.
    pub boxes: BTreeMap<u32, u8>,
    /// The towns in alert, strongest first.
    pub towns: Vec<TownLevel>,
    /// ms.
    pub time: i64,
    pub quakes: Vec<TrackedQuake>,
}

/// A station's place and the town it stands in.
#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct StationInfo {
    #[serde(deserialize_with = "code")]
    pub code: u32,
    #[serde(deserialize_with = "number")]
    pub lat: f64,
    #[serde(deserialize_with = "number")]
    pub lon: f64,
}

fn code<'de, D: Deserializer<'de>>(d: D) -> Result<u32, D::Error> {
    Ok(as_f64(&Value::deserialize(d)?) as u32)
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Station {
    /// Where it has stood; the last is current.
    pub info: Vec<StationInfo>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub net: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub work: Option<bool>,
}

impl Station {
    pub fn at(&self) -> Option<&StationInfo> {
        self.info.last()
    }
}

pub type Stations = HashMap<String, Station>;

/// A town in a report: its level, and where it is marked.
#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ReportTown {
    #[serde(deserialize_with = "integer")]
    pub int: i64,
    #[serde(deserialize_with = "number")]
    pub lat: f64,
    #[serde(deserialize_with = "number")]
    pub lon: f64,
}

#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct ReportCounty {
    #[serde(deserialize_with = "integer")]
    pub int: i64,
    pub town: Ordered<ReportTown>,
}

/// A JSON object in the order the server wrote it: the reports list the
/// strongest places first, and are read out in that order.
#[derive(Clone, Debug, PartialEq)]
pub struct Ordered<T>(pub Vec<(String, T)>);

impl<T> Default for Ordered<T> {
    fn default() -> Self {
        Self(Vec::new())
    }
}

impl<T: Serialize> Serialize for Ordered<T> {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.0.iter().map(|(k, v)| (k, v)))
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Ordered<T> {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Visitor<T>(std::marker::PhantomData<T>);
        impl<'de, T: Deserialize<'de>> serde::de::Visitor<'de> for Visitor<T> {
            type Value = Ordered<T>;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("an object")
            }
            fn visit_unit<E>(self) -> Result<Self::Value, E> {
                Ok(Ordered::default())
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(
                self,
                mut map: A,
            ) -> Result<Self::Value, A::Error> {
                let mut out = Vec::new();
                while let Some(entry) = map.next_entry()? {
                    out.push(entry);
                }
                Ok(Ordered(out))
            }
        }
        d.deserialize_any(Visitor(std::marker::PhantomData))
    }
}

/// An earthquake report: a row of the list, and with `list` its detail.
#[derive(Clone, Serialize, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Report {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "number")]
    pub lat: f64,
    #[serde(deserialize_with = "number")]
    pub lon: f64,
    #[serde(deserialize_with = "number")]
    pub depth: f64,
    #[serde(deserialize_with = "text")]
    pub loc: String,
    #[serde(deserialize_with = "number")]
    pub mag: f64,
    #[serde(deserialize_with = "integer")]
    pub time: i64,
    /// TREM's own record of the earthquake, its time; 0 for none.
    #[serde(deserialize_with = "integer")]
    pub trem: i64,
    #[serde(deserialize_with = "integer")]
    pub int: i64,
    pub list: Ordered<ReportCounty>,
}

impl Report {
    /// Whether CWA gave it a number: one felt only in a small area gets none,
    /// and its id starts with the year's `000`.
    pub fn numbered(&self) -> bool {
        !self.number().contains("000")
    }

    /// The id's first part.
    pub fn number(&self) -> &str {
        self.id.split('-').next().unwrap_or_default()
    }

    pub fn at(&self) -> Coord {
        Coord {
            lon: self.lon,
            lat: self.lat,
        }
    }
}

/// A shake report: the towns at each level, from 1 up.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Intensity {
    /// The time of the shake, ms.
    pub id: i64,
    pub serial: i64,
    pub status: String,
    pub max: u8,
    pub area: Area,
    pub ended: bool,
}

/// A long-period ground motion report: each station's class.
#[derive(Clone, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct Lpgm {
    #[serde(deserialize_with = "integer")]
    pub id: i64,
    #[serde(deserialize_with = "integer")]
    pub time: i64,
    pub list: Vec<LpgmStation>,
    #[serde(rename = "LpgmEnd", deserialize_with = "truthy")]
    pub ended: bool,
}

#[derive(Clone, Deserialize, Debug, Default, PartialEq)]
#[serde(default)]
pub struct LpgmStation {
    #[serde(deserialize_with = "text")]
    pub id: String,
    #[serde(deserialize_with = "integer")]
    pub lpgm: i64,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_eew_reads_with_whatever_it_lacks() {
        let list = serde_json::json!([
            {"id": 1150811, "author": "cwa", "serial": 3, "status": 1, "final": 1,
             "eq": {"lat": 23.9, "lon": 121.6, "depth": 10, "mag": 5.8, "loc": "花蓮縣", "time": 1790000000000i64,
                    "max": 6, "area": {"5": [970, 972]}}},
            {"id": "x"},
            7,
        ]);
        let eews = read_eews(&list);
        assert_eq!(eews.len(), 2);
        assert_eq!(eews[0].id, "1150811");
        assert!(eews[0].alert() && eews[0].last);
        assert_eq!(eews[0].eq.area[&5], [970, 972]);
        assert_eq!((eews[1].eq.time, eews[1].last), (0, false));
    }

    #[test]
    fn a_report_keeps_the_order_of_its_places() {
        let text = r#"{"id":"115001-2026","mag":5,"list":{"花蓮縣":{"int":4,"town":{"秀林鄉":{"int":4,"lat":24,"lon":121}}},"宜蘭縣":{"int":3,"town":{}}}}"#;
        let report: Report = serde_json::from_str(text).unwrap();
        let names: Vec<_> = report.list.0.iter().map(|(k, _)| k.as_str()).collect();
        assert_eq!(names, ["花蓮縣", "宜蘭縣"]);
        let again: Report = serde_json::from_str(&serde_json::to_string(&report).unwrap()).unwrap();
        assert_eq!(again, report);
    }
}
