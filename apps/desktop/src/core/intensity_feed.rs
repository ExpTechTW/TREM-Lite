//! Shake reports as the servers write them, in the shape the app reads.
//!
//! The archive (api/v3/trem/intensity/{unix seconds}) answers with the reports
//! in force at that second:
//!
//!   [{"source":"core-tnn1","id":1790494393,"serial":2,"status":"final",
//!     "ts":1790494463840,"eq":[1790494393],"area":{"2":[970],"1":[972,973]}}]
//!
//! `id` identifies the shake cycle: the epoch second of the event that opened
//! it, on both nodes alike. The app treats a report's id as its time in
//! milliseconds (its age, the time shown in a notification), so it is scaled
//! here. `max` is not sent; it is the highest level in `area`, which lists only
//! levels 1 and up. A new `serial` is what marks an update.

use chrono::{FixedOffset, NaiveDateTime, TimeZone};
use serde_json::Value;

use super::types::{read_area, Area, Intensity};

/// The highest level in an area, 0 when it lists none.
fn highest(area: &Area) -> u8 {
    area.keys().next_back().copied().unwrap_or(0)
}

pub fn read_json(value: &Value) -> Option<Vec<Intensity>> {
    let list = value.as_array()?;
    let one = |r: &Value| {
        let area = read_area(&r["area"]);
        Some(Intensity {
            id: r["id"].as_f64()? as i64 * 1000,
            serial: r["serial"].as_f64()? as i64,
            status: r["status"].as_str().unwrap_or_default().to_string(),
            max: highest(&area),
            area,
            ended: false,
        })
    };
    Some(list.iter().filter_map(one).collect())
}

/// The XML's level codes, JMA-style, back to the 0–9 levels (index).
const LEVEL_CODES: [&str; 10] = ["0", "1", "2", "3", "4", "5-", "5+", "6-", "6+", "7"];

/// What is between `from` and the next `to`, and what follows that.
fn between<'a>(text: &'a str, from: &str, to: &str) -> Option<(&'a str, &'a str)> {
    let rest = &text[text.find(from)? + from.len()..];
    let end = rest.find(to)?;
    Some((&rest[..end], &rest[end + to.len()..]))
}

fn field<'a>(text: &'a str, name: &str) -> Option<&'a str> {
    Some(between(text, &format!("<{name}>"), &format!("</{name}>"))?.0)
}

/// One shake report of the realtime stream's trem.intensity.v1 topic, which
/// the SSE server sends as TREM XML (sse-server-go trem_xml.md §2):
///
///   <Head><EventID>20260726203641</EventID><InfoType>發表</InfoType>
///     <Serial>1</Serial>…</Head>
///   <Body>…<Area level="2"><Town code="100"/>…</Area>…</Body>
///
/// EventID is the shake id as YYYYMMDDHHMMSS in +08:00 — the same instant as
/// the archive's epoch seconds — so both come out with the same id.
pub fn read_xml(xml: &str) -> Option<Intensity> {
    let (head, _) = between(xml, "<Head>", "</Head>")?;
    // The shake id, not one of the RelatedEewEvents.
    let own = match between(head, "<RelatedEewEvents>", "</RelatedEewEvents>") {
        Some((_, after)) => {
            let before = &head[..head.find("<RelatedEewEvents>")?];
            field(before, "EventID").or_else(|| field(after, "EventID"))
        }
        None => field(head, "EventID"),
    };
    let at = NaiveDateTime::parse_from_str(own?, "%Y%m%d%H%M%S").ok()?;
    let at = FixedOffset::east_opt(8 * 3600)?
        .from_local_datetime(&at)
        .single()?;
    let serial = field(head, "Serial")?.parse().ok()?;

    let mut area = Area::new();
    let mut rest = xml;
    while let Some((body, after)) = between(rest, "<Area level=\"", "</Area>") {
        rest = after;
        let Some((code, mut towns)) = body.split_once("\">") else {
            continue;
        };
        let Some(level) = LEVEL_CODES.iter().position(|c| *c == code) else {
            continue;
        };
        if level == 0 {
            continue;
        }
        let codes: &mut Vec<u32> = area.entry(level as u8).or_default();
        while let Some((code, more)) = between(towns, "<Town code=\"", "\"") {
            towns = more;
            codes.extend(code.parse::<u32>().ok());
        }
    }
    let status = match field(head, "InfoType").unwrap_or_default() {
        "發表" => "issued",
        "更新" => "updated",
        "最終" => "final",
        "取消" => "cancel",
        other => other,
    };
    Some(Intensity {
        id: at.timestamp_millis(),
        serial,
        status: status.to_string(),
        max: highest(&area),
        area,
        ended: false,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sse::fixtures;

    #[test]
    fn both_forms_come_out_the_same() {
        let xml = read_xml(fixtures::XML).unwrap();
        let json = read_json(&serde_json::json!([
            {"id": 1_789_617_600, "serial": 1, "status": "issued", "area": {"2": [970], "1": [972, 973]}},
            {"serial": 1},
        ]));
        assert_eq!(json, Some(vec![xml.clone()]));
        assert_eq!((xml.max, &xml.area[&1][..]), (2, &[972, 973][..]));
    }

    #[test]
    fn the_id_is_not_a_related_eews() {
        let head = |ids: &str| {
            format!("<Head>{ids}<InfoType>取消</InfoType><Serial>4</Serial></Head><Body><Area level=\"6+\"><Town code=\"100\"/></Area></Body>")
        };
        let related = "<RelatedEewEvents><EventID>20200101000000</EventID></RelatedEewEvents>";
        let own = "<EventID>20260917120000</EventID>";
        for ids in [format!("{own}{related}"), format!("{related}{own}")] {
            let r = read_xml(&head(&ids)).unwrap();
            assert_eq!(r.id, 1_789_617_600_000);
            assert_eq!((r.status.as_str(), r.max), ("cancel", 8));
        }
        assert_eq!(read_xml(&head(related)), None);
        assert_eq!(read_xml("<html/>"), None);
    }
}
