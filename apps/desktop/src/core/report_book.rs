//! The report list and which reports have been announced, kept from two
//! sources: the HTTP list (`GET /api/v2/eq/report?limit=N`, at start and after
//! every stream reconnect) and the live stream's eq.report.v1 messages in
//! between. Nothing here touches the network, the map or the clock;
//! reports.rs does those.
//!
//! The list stays what the HTTP list is — newest first, at most `limit` rows,
//! only reports felt somewhere (`int` ≥ `min_int`, the list's own default
//! filter) — with the stream's rows merged in. A row the stream brought and no
//! HTTP list has carried yet is kept across an HTTP list that lacks it: a
//! report's first message comes before it is stored, and a list fetched a
//! moment later need not have it.
//!
//! Each report is remembered by id, with what makes it that earthquake: origin
//! time, epicentre, depth and magnitude. An id not seen before is a new
//! report; a seen id whose earthquake has changed is an update (CWA revised
//! it). Not the list's md5: the server hashes the whole station list into it,
//! and the two core nodes stored different station lists for the 2026-08-25
//! 15:00 report — tyo1 kept a station CWA later removed — so every switch
//! between them released that report again. The ids are capped at `seen_limit`,
//! oldest evicted.
//!
//! A report's first stream message (reason 0) is CWA's realtime release; the
//! stored version follows (reason 1–3, and the HTTP list) with its coordinates
//! rounded to 2 decimals and the station list possibly different. So the first
//! stored version of a report known from reason 0 alone is compared loosely:
//! only a real change (another origin time, depth, magnitude, or an epicentre
//! moved further than rounding moves it) is an update.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::types::Report;

/// What identifies an earthquake (see the top of this file).
#[derive(Clone, Copy, PartialEq)]
struct Quake {
    time: i64,
    lat: f64,
    lon: f64,
    depth: f64,
    mag: f64,
}

impl Quake {
    fn of(r: &Report) -> Self {
        Self {
            time: r.time,
            lat: r.lat,
            lon: r.lon,
            depth: r.depth,
            mag: r.mag,
        }
    }

    /// The same earthquake once rounding is allowed for: the stored version
    /// rounds the epicentre to 2 decimals (half a hundredth either way; a
    /// little more for floating point). Depth and magnitude carry one decimal
    /// in both.
    fn close(&self, b: &Self) -> bool {
        (self.time - b.time).abs() < 1000
            && (self.lat - b.lat).abs() <= 0.0051
            && (self.lon - b.lon).abs() <= 0.0051
            && (self.depth - b.depth).abs() < 0.05
            && (self.mag - b.mag).abs() < 0.05
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub report: Report,
    /// A report already seen whose earthquake changed.
    pub update: bool,
    /// Under `fresh_ms` old: the only kind announced.
    pub fresh: bool,
}

pub struct Options {
    /// Rows kept, as the HTTP list's `limit`.
    pub limit: usize,
    /// Ids remembered.
    pub seen_limit: usize,
    /// A report older than this is not announced (and its reason-3 resend is
    /// ignored).
    pub fresh_ms: i64,
    /// The lowest `int` the list holds: the HTTP list's own `minIntensity`.
    pub min_int: i64,
}

#[derive(Debug, Default, PartialEq)]
pub struct ListResult {
    /// The first HTTP list: it only seeds what has been seen.
    pub first: bool,
    /// New and changed reports, newest first. Empty for the first list.
    pub changes: Vec<Change>,
    /// Ids known from reason 0 alone whose stored version has now arrived.
    pub confirmed: Vec<String>,
}

#[derive(Debug, PartialEq)]
pub struct StreamResult {
    /// The list changed: a row added, replaced or moved.
    pub list_changed: bool,
    /// A new or revised report.
    pub change: Option<Change>,
    /// The report as the stream sent it, with its town intensities.
    pub detail: Report,
    /// Known from reason 0 alone until this message.
    pub confirmed: bool,
}

/// Why a message was skipped outright.
#[derive(Debug, PartialEq, Eq)]
pub enum Skipped {
    Invalid,
    OldBackfill,
    Unfelt,
}

/// A stream report's `data` as the report itself, its `int` taken from the
/// highest county. `None` when it is not a report.
pub fn read_stream_report(data: &Value) -> Option<Report> {
    let number = |name: &str| data.get(name).is_some_and(Value::is_number);
    if !["time", "lat", "lon", "depth", "mag"]
        .into_iter()
        .all(number)
    {
        return None;
    }
    let mut report = Report::deserialize(data).ok()?;
    if !data["id"].is_string() || report.id.is_empty() {
        return None;
    }
    report.int = report.list.0.iter().map(|(_, c)| c.int).max().unwrap_or(0);
    report.trem = 0;
    Some(report)
}

/// Where a row goes in a newest-first list: before the first one that is older.
fn place(list: &[Report], row: &Report) -> usize {
    list.iter()
        .position(|r| r.time < row.time)
        .unwrap_or(list.len())
}

pub struct ReportBook {
    options: Options,
    /// The full list, newest first.
    pub list: Arc<Vec<Report>>,
    /// An HTTP list has been applied.
    pub seeded: bool,
    /// With when each was last remembered, for the cap.
    seen: HashMap<String, (Quake, u64)>,
    remembered: u64,
    /// Ids known from a reason-0 message alone.
    provisional: HashSet<String>,
    /// Rows from the stream that no HTTP list has carried yet, oldest first.
    streamed: Vec<Report>,
}

impl ReportBook {
    pub fn new(options: Options) -> Self {
        Self {
            options,
            list: Arc::default(),
            seeded: false,
            seen: HashMap::new(),
            remembered: 0,
            provisional: HashSet::new(),
            streamed: Vec::new(),
        }
    }

    /// A list kept from the last run, shown until the first HTTP list. Nothing
    /// is remembered from it.
    pub fn restore(&mut self, mut list: Vec<Report>) {
        list.truncate(self.options.limit);
        self.list = Arc::new(list);
    }

    fn known(&self, id: &str) -> Option<Quake> {
        self.seen.get(id).map(|(quake, _)| *quake)
    }

    fn remember(&mut self, r: &Report) {
        self.remembered += 1;
        self.seen
            .insert(r.id.clone(), (Quake::of(r), self.remembered));
        while self.seen.len() > self.options.seen_limit {
            let oldest = self.seen.iter().min_by_key(|(_, (_, at))| *at);
            let Some(oldest) = oldest.map(|(id, _)| id.clone()) else {
                break;
            };
            self.seen.remove(&oldest);
        }
    }

    fn change(&self, report: &Report, update: bool, now: i64) -> Change {
        Change {
            report: report.clone(),
            update,
            fresh: now - report.time < self.options.fresh_ms,
        }
    }

    /// An HTTP list, newest first, as the server sent it.
    pub fn apply_list(&mut self, rows: Vec<Report>, now: i64) -> ListResult {
        let mut merged = rows.clone();
        self.streamed.retain(|s| !rows.iter().any(|r| r.id == s.id));
        for row in &self.streamed {
            merged.insert(place(&merged, row), row.clone());
        }
        merged.truncate(self.options.limit);
        // Rows the stream brought that have fallen off the end are done with.
        self.streamed
            .retain(|s| merged.iter().any(|r| r.id == s.id));
        self.list = Arc::new(merged);

        let mut result = ListResult {
            first: !self.seeded,
            ..ListResult::default()
        };
        if result.first {
            self.seeded = true;
            // Oldest first, so the cap evicts genuinely old reports first.
            for r in rows.iter().rev() {
                if self.provisional.remove(&r.id) {
                    result.confirmed.push(r.id.clone());
                }
                self.remember(r);
            }
            return result;
        }
        for r in &rows {
            let before = self.known(&r.id);
            let quake = Quake::of(r);
            let was_provisional = self.provisional.remove(&r.id);
            if let Some(before) = before {
                if was_provisional {
                    result.confirmed.push(r.id.clone());
                    if before.close(&quake) {
                        self.remember(r);
                        continue;
                    }
                } else if before == quake {
                    continue;
                }
            }
            self.remember(r);
            result.changes.push(self.change(r, before.is_some(), now));
        }
        result
    }

    /// One eq.report.v1 message.
    pub fn apply_stream(
        &mut self,
        reason: i64,
        data: &Value,
        now: i64,
    ) -> Result<StreamResult, Skipped> {
        let detail = read_stream_report(data).ok_or(Skipped::Invalid)?;
        let mut row = detail.clone();
        row.list = Default::default();
        // Mostly old reports sent again by monthly maintenance; a recent one
        // (one that was missed) is taken like any other.
        if reason == 3 && now - row.time >= self.options.fresh_ms {
            return Err(Skipped::OldBackfill);
        }
        // Not on the list the HTTP API gives either.
        if row.int < self.options.min_int {
            return Err(Skipped::Unfelt);
        }

        let mut result = StreamResult {
            list_changed: self.put(&row),
            change: None,
            detail,
            confirmed: false,
        };

        // Announced or not.
        let quake = Quake::of(&row);
        let update = match self.known(&row.id) {
            None => {
                if reason == 0 {
                    self.provisional.insert(row.id.clone());
                }
                false
            }
            Some(before) if reason == 0 => {
                // Another realtime version: against the stored one only a real
                // change counts.
                let same = if self.provisional.contains(&row.id) {
                    before == quake
                } else {
                    before.close(&quake)
                };
                if same {
                    return Ok(result);
                }
                true
            }
            Some(before) if self.provisional.remove(&row.id) => {
                result.confirmed = true;
                if before.close(&quake) {
                    self.remember(&row);
                    return Ok(result);
                }
                true
            }
            Some(before) => {
                if before == quake {
                    return Ok(result);
                }
                true
            }
        };
        self.remember(&row);
        result.change = Some(self.change(&row, update, now));
        Ok(result)
    }

    /// Replace the list's row, or put it in its place; whether that changed it.
    fn put(&mut self, row: &Report) -> bool {
        let at = self.list.iter().position(|r| r.id == row.id);
        // TREM's own record is only in the HTTP list; its absence here is no change.
        if at.is_some_and(|at| {
            Report {
                trem: 0,
                ..self.list[at].clone()
            } == *row
        }) {
            return false;
        }
        let mut list = self.list.to_vec();
        if let Some(at) = at {
            list.remove(at);
        }
        let to = place(&list, row);
        if to < self.options.limit {
            list.insert(to, row.clone());
            list.truncate(self.options.limit);
            self.streamed.retain(|s| s.id != row.id);
            self.streamed.push(row.clone());
        } else if at.is_none() {
            return false;
        }
        self.list = Arc::new(list);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::core::sse::fixtures;
    use serde_json::json;

    const H: i64 = 3_600_000;
    const NOW: i64 = 1_794_200_000_000;

    fn book(limit: usize) -> ReportBook {
        ReportBook::new(Options {
            limit,
            seen_limit: 200,
            fresh_ms: 48 * H,
            min_int: 1,
        })
    }

    fn id(n: i64) -> String {
        format!("115{n:03}-2026-1109-0000{n:02}")
    }

    /// A row as the HTTP list has it. Larger `n` is newer, all under 2 h old.
    fn row(n: i64) -> Report {
        Report {
            id: id(n),
            lat: 23.0 + n as f64 / 100.0,
            lon: 121.0 + n as f64 / 100.0,
            depth: 10.0,
            loc: format!("place {n}"),
            mag: 4.0,
            time: NOW - (100 - n) * 60_000,
            int: 2,
            ..Report::default()
        }
    }

    /// Rows newest first, as the HTTP list sends them.
    fn list(ns: &[i64]) -> Vec<Report> {
        let mut ns = ns.to_vec();
        ns.sort_by_key(|n| std::cmp::Reverse(*n));
        ns.into_iter().map(row).collect()
    }

    /// A stream message's `data` for a row, with a county list giving its `int`.
    fn streamed(r: &Report) -> Value {
        json!({
            "id": r.id, "lat": r.lat, "lon": r.lon, "depth": r.depth, "mag": r.mag, "time": r.time, "loc": r.loc,
            "list": {"花蓮縣": {"int": r.int, "town": {"花蓮市": {"lat": 23.9, "lon": 121.6, "int": r.int}}}},
        })
    }

    fn ids(b: &ReportBook) -> Vec<String> {
        b.list.iter().map(|r| r.id.clone()).collect()
    }

    fn id_list(ns: &[i64]) -> Vec<String> {
        ns.iter().map(|&n| id(n)).collect()
    }

    fn seeded(limit: usize, ns: &[i64]) -> ReportBook {
        let mut b = book(limit);
        b.apply_list(list(ns), NOW);
        b
    }

    #[test]
    fn a_stream_report_reads_with_its_highest_county() {
        let read = read_stream_report(&fixtures::report()).unwrap();
        assert_eq!((read.id.as_str(), read.int), ("115079-2026-1109-122157", 3));
        assert_eq!(read.list.0[0].1.town.0[0].0, "草嶺");
        let with = |name: &str, value: Value| {
            let mut data = fixtures::report();
            data[name] = value;
            read_stream_report(&data)
        };
        assert_eq!(with("list", json!({})).unwrap().int, 0);
        assert_eq!(with("list", Value::Null).unwrap().int, 0);
        assert_eq!(with("mag", json!("4.2")), None);
        assert_eq!(with("id", json!("")), None);
        assert_eq!(read_stream_report(&Value::Null), None);
    }

    #[test]
    fn the_first_list_only_seeds() {
        let mut b = book(5);
        b.restore(list(&[1, 2]));
        assert!(!b.seeded);
        assert_eq!(ids(&b), id_list(&[2, 1]));
        let r = b.apply_list(list(&[1, 2, 3]), NOW);
        assert!(r.first && r.changes.is_empty() && b.seeded);
        assert_eq!(ids(&b), id_list(&[3, 2, 1]));
    }

    #[test]
    fn a_new_report_goes_on_top_and_is_announced_once() {
        let mut b = seeded(5, &[1, 2, 3]);
        let r = b.apply_stream(1, &streamed(&row(4)), NOW).unwrap();
        assert!(r.list_changed);
        let change = r.change.unwrap();
        assert_eq!(
            (change.report.id, change.update, change.fresh),
            (id(4), false, true)
        );
        assert_eq!(r.detail.list.0.len(), 1);
        assert_eq!(ids(&b)[0], id(4));

        let again = b.apply_stream(1, &streamed(&row(4)), NOW).unwrap();
        assert!(!again.list_changed && again.change.is_none());
        assert_eq!(ids(&b).len(), 4);
        // On the list already, unchanged: not announced either.
        assert!(b
            .apply_stream(2, &streamed(&row(3)), NOW)
            .unwrap()
            .change
            .is_none());
    }

    #[test]
    fn a_realtime_report_and_its_stored_version_are_one() {
        let mut b = seeded(5, &[1, 2, 3]);
        let live = Report {
            lat: 23.6149,
            lon: 121.0351,
            loc: "realtime".into(),
            ..row(4)
        };
        let first = b.apply_stream(0, &streamed(&live), NOW).unwrap();
        assert!(!first.change.unwrap().update);

        let stored = Report {
            lat: 23.61,
            lon: 121.04,
            loc: "stored".into(),
            ..row(4)
        };
        let second = b.apply_stream(1, &streamed(&stored), NOW).unwrap();
        assert!(second.change.is_none() && second.confirmed && second.list_changed);
        assert_eq!((b.list[0].lat, b.list[0].loc.as_str()), (23.61, "stored"));

        // From here the stored version is the reference: exact again.
        let revised = Report { mag: 4.5, ..stored };
        let third = b.apply_stream(2, &streamed(&revised), NOW).unwrap();
        assert!(third.change.unwrap().update);
    }

    #[test]
    fn a_stored_version_that_really_differs_is_an_update() {
        let mut b = seeded(5, &[1]);
        b.apply_stream(0, &streamed(&row(4)), NOW).unwrap();
        let r = b
            .apply_stream(1, &streamed(&Report { mag: 4.4, ..row(4) }), NOW)
            .unwrap();
        assert!(r.confirmed && r.change.unwrap().update);
    }

    #[test]
    fn old_backfill_is_ignored_and_a_recent_one_taken() {
        let mut b = seeded(5, &[50, 60, 70]);
        let old = Report {
            time: NOW - 30 * 24 * H,
            ..row(1)
        };
        assert_eq!(
            b.apply_stream(3, &streamed(&old), NOW),
            Err(Skipped::OldBackfill)
        );
        let missed = Report {
            time: NOW - 2 * H,
            ..row(99)
        };
        let change = b
            .apply_stream(3, &streamed(&missed), NOW)
            .unwrap()
            .change
            .unwrap();
        assert!(!change.update && change.fresh);
        // In its place by origin time: older than the three on the list.
        assert_eq!(ids(&b), id_list(&[70, 60, 50, 99]));
    }

    #[test]
    fn unfelt_and_unreadable_reports_are_skipped() {
        let mut b = seeded(5, &[1, 2]);
        let mut data = streamed(&row(5));
        data["list"] = json!({});
        assert_eq!(b.apply_stream(1, &data, NOW), Err(Skipped::Unfelt));
        assert_eq!(
            b.apply_stream(1, &json!({"id": "x"}), NOW),
            Err(Skipped::Invalid)
        );
        assert_eq!(ids(&b).len(), 2);
    }

    #[test]
    fn newest_first_and_never_longer_than_the_limit() {
        let mut b = seeded(3, &[10, 20, 30]);
        b.apply_stream(1, &streamed(&row(25)), NOW).unwrap();
        assert_eq!(ids(&b), id_list(&[30, 25, 20]));
        let r = b.apply_stream(1, &streamed(&row(5)), NOW).unwrap();
        assert!(!r.list_changed);
        assert_eq!(ids(&b), id_list(&[30, 25, 20]));
    }

    #[test]
    fn before_any_http_list_a_stream_report_is_still_new() {
        let mut b = book(5);
        let r = b.apply_stream(1, &streamed(&row(4)), NOW).unwrap();
        assert!(!r.change.unwrap().update);
        let r = b.apply_list(list(&[1, 2, 3, 4]), NOW);
        assert!(r.first && r.changes.is_empty());
    }

    #[test]
    fn a_report_issued_while_disconnected_is_announced_once() {
        let mut b = seeded(5, &[1, 2, 3]);
        let r = b.apply_list(list(&[1, 2, 3, 4]), NOW);
        assert_eq!(
            r.changes,
            [Change {
                report: row(4),
                update: false,
                fresh: true
            }]
        );
        assert!(b
            .apply_stream(1, &streamed(&row(4)), NOW)
            .unwrap()
            .change
            .is_none());
        assert!(b.apply_list(list(&[1, 2, 3, 4]), NOW).changes.is_empty());
    }

    #[test]
    fn a_list_that_lacks_what_the_stream_just_brought_keeps_it() {
        let mut b = seeded(5, &[1, 2, 3]);
        b.apply_stream(0, &streamed(&row(5)), NOW).unwrap();
        let r = b.apply_list(list(&[1, 2, 3, 4]), NOW);
        assert_eq!(ids(&b), id_list(&[5, 4, 3, 2, 1]));
        assert_eq!(r.changes.len(), 1);
        assert_eq!(r.changes[0].report.id, id(4));
    }

    #[test]
    fn once_the_list_has_it_the_lists_row_wins() {
        let mut b = seeded(5, &[1, 2, 3]);
        let live = Report {
            lat: 23.0549,
            loc: "realtime".into(),
            ..row(5)
        };
        b.apply_stream(0, &streamed(&live), NOW).unwrap();
        let r = b.apply_list(list(&[1, 2, 3, 5]), NOW);
        assert!(r.changes.is_empty());
        assert_eq!(r.confirmed, id_list(&[5]));
        assert_eq!(b.list[0], row(5));
        // No longer held: a later list without it (it was deleted) drops it.
        b.apply_list(list(&[1, 2, 3]), NOW);
        assert_eq!(ids(&b), id_list(&[3, 2, 1]));
    }

    #[test]
    fn revisions_and_late_reports_are_found_by_the_refill() {
        let mut b = seeded(5, &[1, 2, 3]);
        let revised = Report { mag: 4.6, ..row(3) };
        let late = Report {
            time: NOW - 50 * H,
            ..row(0)
        };
        let rows = vec![revised.clone(), row(2), row(1), late.clone()];
        assert_eq!(
            b.apply_list(rows, NOW).changes,
            [
                Change {
                    report: revised,
                    update: true,
                    fresh: true
                },
                Change {
                    report: late,
                    update: false,
                    fresh: false
                },
            ]
        );
    }

    #[test]
    fn stream_rows_that_fall_off_the_end_are_dropped() {
        let mut b = seeded(3, &[10, 20]);
        b.apply_stream(0, &streamed(&row(15)), NOW).unwrap();
        assert_eq!(ids(&b), id_list(&[20, 15, 10]));
        b.apply_list(list(&[10, 20, 30, 40]), NOW);
        assert_eq!(ids(&b), id_list(&[40, 30, 20]));
        // Gone for good, not held for the next list.
        b.apply_list(list(&[20, 30, 40]), NOW);
        assert_eq!(ids(&b), id_list(&[40, 30, 20]));
    }
}
