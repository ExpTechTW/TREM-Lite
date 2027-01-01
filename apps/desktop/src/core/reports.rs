//! The earthquake reports: the list, announcing what is new on it, and which
//! report the map shows between earthquakes.
//!
//! How the list is kept current: the whole of it once at start, then the live
//! stream's eq.report.v1 messages. The stream does not replay what was issued
//! before a connection, so the list is fetched again each time one comes up —
//! the first one too, since the start's fetch can be well before it. No timer
//! polls it.
//!
//! Which reports are new, revised or already seen is report_book.rs's: by id
//! and earthquake, not md5, and only one under 48 h old is announced.

use std::sync::Arc;

use serde::Deserialize;
use serde_json::Value;

use super::event::Event;
use super::report_book::{Change, Options, ReportBook, Skipped};
use super::types::{Mode, Report};
use super::{clock, store, Effect, Engine};
use crate::config::IdleMap;
use crate::http;

const REPORTS: &str = "https://api.core.exptech.dev/api/v2/eq/report";
const LIMIT: usize = 75;
const TIMEOUT_MS: u64 = 5_000;
/// The list kept for the next cold start.
const KEPT: &str = "reports";
/// A TREM report this near the shake under survey is that shake's.
const SAME_SHAKE_MS: i64 = 15_000;

pub struct Reports {
    book: ReportBook,
    /// The list last acted on, verbatim.
    text: String,
    /// The report the map shows while no earthquake holds it: the latest one,
    /// or an update for as long as it is being announced.
    shown: Option<Arc<Report>>,
    /// The update being shown until its announcement ends. An RTS alert or EEW
    /// that takes the map over hands it back to the update if it is still
    /// being read; after that, the latest report returns.
    update: Option<String>,
    /// Set by a replay. The stream is closed while one runs, so reports issued
    /// meanwhile come with the next list fetched after it: they are remembered
    /// without being announced.
    quiet_next: bool,
}

impl Default for Reports {
    fn default() -> Self {
        Self {
            book: ReportBook::new(Options {
                limit: LIMIT,
                seen_limit: 200,
                fresh_ms: 48 * 60 * 60 * 1000,
                // The HTTP list's own default: unfelt reports are not on it.
                min_int: 1,
            }),
            text: String::new(),
            shown: None,
            update: None,
            quiet_next: false,
        }
    }
}

/// The report list's body, verbatim, or `None` on any failure.
async fn fetch_list() -> Option<String> {
    let url = format!("{REPORTS}?limit={LIMIT}");
    match http::request(&url, http::Options::timeout_ms(TIMEOUT_MS)).await {
        Ok(answer) if answer.ok() => Some(answer.text()),
        Ok(answer) => {
            log::warn!(target: "report", "地震報告取得失敗（HTTP {}）：{url}", answer.status);
            None
        }
        Err(why) => {
            log::warn!(target: "report", "地震報告取得失敗：{url} {why}");
            None
        }
    }
}

/// One report with its town intensities, or `None` on any failure.
async fn fetch(id: String) -> Option<Report> {
    let url = format!("{REPORTS}/{id}");
    let value = http::json(&url, http::Options::timeout_ms(TIMEOUT_MS)).await?;
    let report = Report::deserialize(value).ok()?;
    (!report.id.is_empty()).then_some(report)
}

fn parse_list(text: &str) -> Option<Vec<Report>> {
    let rows: Vec<Value> = serde_json::from_str(text).ok()?;
    let read = |row| Report::deserialize(row).ok();
    let known = |r: &Report| !r.id.is_empty();
    Some(rows.into_iter().filter_map(read).filter(known).collect())
}

/// The CWA or TREM web page of a report.
fn page(report: &Report) -> String {
    if report.trem != 0 {
        return format!(
            "https://api.exptech.dev/file/trem_info.html?id={}",
            report.trem
        );
    }
    // Its second part is not in the page's name.
    let mut parts: Vec<&str> = report.id.split('-').collect();
    if parts.len() > 1 {
        parts.remove(1);
    }
    format!(
        "https://www.cwa.gov.tw/V8/C/E/EQ/EQ{}.html",
        parts.join("-")
    )
}

impl Engine {
    pub(super) fn reports_start(&mut self) {
        if let Some(list) = store::load::<Vec<Report>>(KEPT).filter(|l| !l.is_empty()) {
            self.reports.book.restore(list);
            self.show_rows();
        }
        self.refresh_reports("啟動");
    }

    pub(super) fn reports_on(&mut self, event: &Event) {
        match event {
            Event::ReportRelease { report, update } => {
                self.reports.update = update.then(|| report.id.clone());
                self.show_report(report.clone());
                let survey = self.view.panel.survey;
                let near = |at: i64| (report.trem - at).abs() < SAME_SHAKE_MS;
                if report.trem != 0 && survey.is_some_and(|(at, _)| near(at)) {
                    self.view.panel.survey = None;
                }
            }
            Event::ReportSpeechEnd(id) => self.end_update(id),
            Event::Replay { active, report } => {
                if *active {
                    self.reports.quiet_next = true;
                }
                self.view.panel.replayed = report.clone();
                self.show_rows();
            }
            _ => {}
        }
    }

    /// Open a report's web page.
    pub fn open_report(&mut self, report: &Report) {
        self.effect(Effect::OpenUrl(page(report)));
    }

    // ─── the list ───────────────────────────────────────────────────────────

    /// The panel's rows. A replay hides the reports that had not happened yet,
    /// but the one it was started from is five seconds newer than its start:
    /// that row stays, with its yellow frame.
    fn show_rows(&mut self) {
        let list = &self.reports.book.list;
        let rows = match self.replay_start {
            None => list.clone(),
            Some(start) => {
                let replayed = &self.data.replayed;
                let there = |r: &&Report| r.time < start || replayed.as_ref() == Some(&r.id);
                Arc::new(list.iter().filter(there).cloned().collect())
            }
        };
        log::debug!(target: "event", "報告列表更新，共 {} 筆", rows.len());
        self.view.panel.reports = rows;
    }

    /// The panel's rows, and the copy kept for the next cold start: the full
    /// list, never the replay's.
    fn publish_reports(&mut self) {
        self.show_rows();
        store::save(KEPT, &*self.reports.book.list);
    }

    /// Fetch the whole list: at start, and each time the live stream connects.
    pub(super) fn refresh_reports(&mut self, why: &'static str) {
        self.then(fetch_list(), move |e, text| {
            if let Some(text) = text {
                e.take_list(text, why);
            }
        });
    }

    fn take_list(&mut self, text: String, why: &str) {
        let replaying = self.mode.replaying();
        let quiet = !replaying && std::mem::take(&mut self.reports.quiet_next);
        // An unchanged list is the usual answer, and there is nothing to do
        // with one: every id in it has been seen.
        if self.reports.book.seeded && text == self.reports.text {
            return;
        }
        let Some(list) = parse_list(&text) else {
            return;
        };
        self.reports.text = text;
        let count = list.len();
        let result = self.reports.book.apply_list(list, clock::now());
        if result.first {
            log::info!(target: "report", "報告列表首次載入（{why}），共 {count} 筆");
        } else {
            log::debug!(target: "report", "報告列表有變動（{why}），共 {count} 筆");
        }
        self.publish_reports();
        // The first list only seeds what has been seen: no report event.
        if result.first {
            return self.seed_idle_map();
        }

        for id in result.confirmed {
            self.adopt_stored(id);
        }
        for change in &result.changes {
            log_change(change, why);
        }
        if quiet && !result.changes.is_empty() {
            let n = result.changes.len();
            log::info!(target: "report", "重播期間發布的 {n} 筆報告只記下，不發布");
        }
        // Remember live arrivals while replaying so they do not become false
        // "new" reports afterwards, but never surface one in replay mode.
        if replaying || quiet {
            return;
        }
        // The list is newest first.
        if let Some(change) = result.changes.into_iter().find(|c| c.fresh) {
            self.release(change, None);
        }
    }

    /// Start with the newest report on the idle map: it would have none to
    /// fall back to until one is issued.
    fn seed_idle_map(&mut self) {
        let Some(id) = self.view.panel.reports.first().map(|r| r.id.clone()) else {
            return;
        };
        let epoch = self.data.epoch;
        self.then(fetch(id), move |e, detail| {
            if let Some(report) = detail.filter(|_| e.data.epoch == epoch) {
                e.show_report(Arc::new(report));
            }
        });
    }

    /// An eq.report.v1 message from the live stream.
    pub(super) fn take_stream_report(&mut self, reason: i64, data: Value) {
        let applied = self.reports.book.apply_stream(reason, &data, clock::now());
        let result = match applied {
            Ok(result) => result,
            Err(Skipped::Invalid) => {
                log::warn!(target: "report", "即時報告訊息格式不對，略過：reason {reason}");
                return;
            }
            Err(skipped) => {
                let why = match skipped {
                    Skipped::OldBackfill => "維護回填的舊報告",
                    _ => "全臺最大震度未達列表門檻",
                };
                log::debug!(target: "report", "即時報告 {} 略過：{why}", data["id"]);
                return;
            }
        };
        if result.list_changed {
            self.publish_reports();
        }
        if result.confirmed {
            self.adopt_stored(result.detail.id.clone());
        }
        if let Some(change) = result.change {
            log_change(&change, &format!("即時 reason {reason}"));
            if change.fresh && !self.mode.replaying() {
                self.release(change, Some(result.detail));
            }
        }
    }

    /// Announce a new or revised report, with its town intensities (the
    /// detail). One issued a moment ago may not be stored yet (404 until
    /// then); the stream's own copy, when there is one, carries them too.
    fn release(&mut self, change: Change, fallback: Option<Report>) {
        let epoch = self.data.epoch;
        self.then(fetch(change.report.id), move |e, detail| {
            let report = detail.or(fallback).filter(|_| e.data.epoch == epoch);
            if let Some(report) = report {
                e.emit(Event::ReportRelease {
                    report: Arc::new(report),
                    update: change.update,
                });
            }
        });
    }

    // ─── the one on the map ─────────────────────────────────────────────────

    /// Make `report` the one shown, and draw it at once. Kept whether or not
    /// it is drawn: the idle map may be switched back to reports later.
    fn show_report(&mut self, report: Arc<Report>) {
        self.reports.shown = Some(report);
        // Not over the live stations when those are the user's idle map. An
        // earthquake still under way clears it with its next frame.
        if self.idle() != Some(IdleMap::Rts) {
            self.draw_last_report();
        }
    }

    /// Make `report` the one shown, drawn with the next frame, which does so
    /// only while the map is not taken by an alert.
    fn show_when_idle(&mut self, report: Report) {
        self.reports.shown = Some(Arc::new(report));
        self.resend_rts();
    }

    /// The report the map falls back to, and the camera on it.
    pub(super) fn draw_last_report(&mut self) {
        if let Some(report) = &self.reports.shown {
            self.view.map.report = Some(report.clone());
            self.fit_report();
        }
    }

    /// The announcement of update `id` is over: back to the latest report.
    fn end_update(&mut self, id: &str) {
        if self.reports.update.as_deref() != Some(id) {
            return; // a later report has taken over
        }
        self.reports.update = None;
        let latest = self.reports.book.list.first().map(|r| r.id.clone());
        let Some(latest) = latest.filter(|latest| latest != id) else {
            return; // the update is the latest report
        };
        self.then(fetch(latest), |e, detail| {
            if let Some(report) = detail.filter(|_| e.reports.update.is_none()) {
                e.show_when_idle(report);
            }
        });
    }

    /// A report shown from its realtime copy (the stream's first message) is
    /// now stored: show the stored version, whose station list may differ.
    fn adopt_stored(&mut self, id: String) {
        let shown = {
            let id = id.clone();
            move |e: &Self| {
                e.mode == Mode::Live && e.reports.shown.as_ref().is_some_and(|r| r.id == id)
            }
        };
        if !shown(self) {
            return;
        }
        self.then(fetch(id), move |e, detail| {
            if let Some(report) = detail.filter(|_| shown(e)) {
                e.show_when_idle(report);
            }
        });
    }
}

/// Named in the log, so the next "why did this report pop up" has an answer.
fn log_change(change: &Change, via: &str) {
    let r = &change.report;
    log::info!(
        target: "report",
        "{} {}｜{} M{} 深 {} km（{via}）{}",
        if change.update { "報告修正" } else { "新報告" },
        r.id, r.loc, r.mag, r.depth,
        if change.fresh { "" } else { "｜發震超過 48 小時，不發布" }
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_reports_page_is_named_without_its_second_part() {
        let mut report = Report {
            id: "115081-2026-0917-120000".into(),
            ..Report::default()
        };
        assert_eq!(
            page(&report),
            "https://www.cwa.gov.tw/V8/C/E/EQ/EQ115081-0917-120000.html"
        );
        report.trem = 1_790_000_000_000;
        assert!(page(&report).ends_with("?id=1790000000000"));
    }

    #[test]
    fn a_bad_row_costs_only_itself() {
        let list = parse_list(r#"[{"id":"a"},null,3,{"id":"b","list":{}},{}]"#).unwrap();
        let ids: Vec<_> = list.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, ["a", "b"]);
        assert!(parse_list("{}").is_none() && parse_list("<html>").is_none());
    }
}
