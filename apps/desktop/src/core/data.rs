//! Where the data comes from, and the one way to change it:
//!
//!   live    the SSE stream (live.rs)
//!   report  a report's replay: the HTTP archives, polled at its clock
//!   file    a file replay: recorded frames under `<data>/replay`
//!
//! Whichever it is, station frames go round as [`Event::Rts`], and the EEWs,
//! shake reports and long-period reports through their lifecycles.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;
use tokio::task::JoinHandle;

use super::event::Event;
use super::live::{LiveEvent, LiveStream};
use super::types::{read_eews, Lpgm, Mode, Report, RtsFrame};
use super::{clock, intensity_feed, rts_frame, text, Effect, Engine};
use crate::logging::fmt_dur;
use crate::{http, paths};

/// Live data this late means the connection is broken.
const LATE_MS: i64 = 3_000;
/// The second between two looks taking this long means the machine slept.
const SLEPT_MS: i64 = 20_000;

/// How long the window stays hidden before the stream sleeps.
const SLEEP_AFTER: Duration = Duration::from_secs(3);

/// How long a replay runs before it leaves by itself. Everything in it is over
/// by then: a shake report, the longest lived, ends 600 s after its shake.
const REPLAY_MAX_MS: i64 = 600_000;

const CORE: &str = "https://api.core.exptech.dev";
/// The long-period archive is served only by api-1; the core nodes answer 401.
const API_1: &str = "https://api-1.exptech.dev";

// ─── the loop's pace ────────────────────────────────────────────────────────

/// How often the loop runs: once a second, slowed while the replay archive
/// answers nothing and eased back once it answers, adjusted at most every 2 s.
struct Pace {
    adjusted: Option<Instant>,
    failures: u32,
    interval: u32,
}

impl Pace {
    const BASE: u32 = 1_000;
    const STEP: u32 = 500;
    const MAX: u32 = 10_000;

    fn new() -> Self {
        Self {
            adjusted: None,
            failures: 0,
            interval: Self::BASE,
        }
    }

    /// Record a poll's outcome; false when it brought nothing and is skipped.
    fn record(&mut self, got: bool, now: Instant) -> bool {
        let last = *self.adjusted.get_or_insert(now);
        if now.saturating_duration_since(last) < Duration::from_secs(2) {
            return true;
        }
        self.adjusted = Some(now);
        self.failures = if got {
            self.failures / 2
        } else {
            (self.failures + 1).min(10)
        };
        self.interval = if got {
            let less = Self::STEP * (self.failures + 1);
            self.interval.saturating_sub(less).max(Self::BASE)
        } else {
            (self.interval + Self::STEP * self.failures).min(Self::MAX)
        };
        got
    }

    fn interval(&self) -> Duration {
        Duration::from_millis(self.interval.into())
    }
}

// ─── what the archives and the recordings hold ──────────────────────────────

/// One second of a replay.
struct Second {
    /// Whether the archives had a frame or a list of EEWs at all.
    answered: bool,
    /// The whole rts.v1 payload: read with the station list at hand.
    rts: Option<Value>,
    eew: Option<Value>,
    intensity: Option<Value>,
    lpgm: Option<Value>,
}

/// An archive's JSON for one second, or `None` when it has none or fails.
///
/// Not stored: each second is asked for once, so an ETag could never match,
/// and writing one a second into the cache would evict the station, report and
/// tile entries that do benefit from it.
async fn ask(archive: String, second: i64) -> Option<Value> {
    let options = http::Options::timeout_ms(1_000).no_store();
    let answer = http::json(&format!("{archive}/{second}"), options).await;
    answer.filter(|v| !v.is_null())
}

/// The archives at `time`: stations and EEWs at every poll, shake reports each
/// 5th, long-period ones each 7th.
async fn poll_archives(time: i64, poll: u32) -> Second {
    let second = (time as f64 / 1000.0).round() as i64;
    let every = |nth: u32, archive: String| async move {
        if poll.is_multiple_of(nth) {
            ask(archive, second).await
        } else {
            None
        }
    };
    let (rts, eew, intensity, lpgm) = tokio::join!(
        every(1, format!("{CORE}/api/v3/trem/rts")),
        every(1, format!("{CORE}/api/v2/eq/eew")),
        every(5, format!("{CORE}/api/v3/trem/intensity")),
        every(7, format!("{API_1}/api/v2/trem/lpgm")),
    );
    Second {
        answered: rts.is_some() || eew.is_some(),
        rts,
        eew,
        intensity,
        lpgm,
    }
}

/// A recorded frame: `<unix ms>.json`, one second of data.
type Recorded = (i64, PathBuf);

/// The time in a recorded frame's name.
fn frame_time(name: &str) -> Option<i64> {
    let digits = name.strip_suffix(".json")?;
    let all = !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit());
    let time: i64 = all.then(|| digits.parse().ok())??;
    (time > 0).then_some(time)
}

/// Every frame in the replay folder, oldest first; none when there is no folder.
fn recorded_frames() -> VecDeque<Recorded> {
    let folder = paths::data().map(|d| d.join("replay"));
    let Some(entries) = folder.ok().and_then(|f| std::fs::read_dir(f).ok()) else {
        return VecDeque::new();
    };
    let mut frames: Vec<Recorded> = entries
        .flatten()
        .filter_map(|e| Some((frame_time(e.file_name().to_str()?)?, e.path())))
        .collect();
    frames.sort();
    frames.into()
}

// ─── the state ──────────────────────────────────────────────────────────────

pub struct Data {
    pace: Pace,
    stream: Option<LiveStream>,
    /// A file replay's frames still to be played.
    frames: VecDeque<Recorded>,
    polls: u32,
    /// The polls that may still be out, to drop at a mode switch.
    asked: Vec<JoinHandle<()>>,
    /// Bumped by every mode switch: an answer still pending across one is dropped.
    pub epoch: u64,
    /// The report a replay was started from.
    pub replayed: Option<String>,
    /// No frames until a station triggers: the window has been hidden a while.
    asleep: bool,
    /// Counts the window's comings and goings, so only the last counts down.
    hides: u64,
    falling_asleep: bool,
    /// When the watch last looked, ms.
    watched: i64,
}

impl Data {
    /// Started to the tray, the stream sleeps from the outset.
    pub fn new(hidden: bool) -> Self {
        Self {
            pace: Pace::new(),
            stream: None,
            frames: VecDeque::new(),
            polls: 0,
            asked: Vec::new(),
            epoch: 0,
            replayed: None,
            asleep: hidden,
            hides: 0,
            falling_asleep: false,
            watched: clock::real_now(),
        }
    }
}

impl Engine {
    pub(super) fn data_start(&mut self) {
        // Recorded frames in the replay folder are played at once, in place of
        // live data.
        let frames = recorded_frames();
        if let Some(&(first, _)) = frames.front() {
            log::info!(target: "data", "找到 {} 個重播檔（replay/），進入檔案重播", frames.len());
            self.switch_mode(Mode::File, Some(first));
            self.data.frames = frames;
            self.emit(Event::Replay {
                active: true,
                report: None,
            });
        }
        self.data_loop();
        self.every(Duration::from_secs(1), Engine::watch_data);
    }

    fn data_loop(&mut self) {
        self.after(self.data.pace.interval(), Engine::data_loop);
        match self.mode {
            Mode::Live => self.run_live(),
            Mode::Report => self.poll_replay(),
            Mode::File => self.play_frame(),
        }
    }

    fn set_rts(&mut self, rts: Option<RtsFrame>) {
        self.active.rts = rts.map(Arc::new);
        self.emit(Event::Rts);
    }

    // ─── live ───────────────────────────────────────────────────────────────

    fn run_live(&mut self) {
        if self.data.stream.is_none() {
            let (handle, epoch) = (self.handle.clone(), self.data.epoch);
            // A closed stream may still be handing out its last chunk: a
            // replay takes none of it.
            let on = move |event| {
                handle.run(move |e| {
                    if e.data.epoch == epoch {
                        e.take_live(event);
                    }
                });
            };
            self.data.stream = Some(LiveStream::open(on, self.data.asleep));
        }
        // An EEW and a shake report both end by age, but the stream sends one
        // only when it is issued, never when it expires: age them here, as
        // every poll does.
        self.process_eews(Vec::new());
        self.process_intensity(Vec::new());
    }

    fn take_live(&mut self, event: LiveEvent) {
        match event {
            LiveEvent::Rts(payload) => {
                let Some(rts) = rts_frame::read(&payload, &self.stations) else {
                    return;
                };
                self.view.panel.last_data = clock::real_now();
                self.set_rts(Some(rts));
            }
            LiveEvent::Eew(list) => self.process_eews(list),
            LiveEvent::Intensity(report) => self.process_intensity(vec![report]),
            // Reports are reports.rs's: it keeps the list, and fetches it again
            // on each connection to fill what the stream does not replay.
            LiveEvent::Report { reason, data } => self.take_stream_report(reason, data),
            LiveEvent::Up => self.refresh_reports("即時連線連上"),
        }
    }

    // ─── the watch and the sleep ────────────────────────────────────────────

    /// No event says that data stopped coming, so this looks once a second.
    /// While the stream sleeps, silence is no broken connection.
    ///
    /// A look long overdue means that the machine slept in between.
    fn watch_data(&mut self) {
        let now = clock::real_now();
        let since = now - std::mem::replace(&mut self.data.watched, now);
        if since > SLEPT_MS {
            log::info!(target: "data", "電腦從睡眠中恢復");
            if let Some(stream) = &self.data.stream {
                stream.renew();
            }
        }
        let silent = now - self.view.panel.last_data > LATE_MS;
        let offline = self.mode == Mode::Live && !self.data.asleep && silent;
        if offline != self.view.panel.offline {
            self.view.panel.offline = offline;
            self.emit(Event::Offline(offline));
        }
    }

    /// The stream sleeps once the window has been hidden a moment, for nobody
    /// sees the map then (live.rs says what still arrives). Waking is
    /// immediate: a window brought back by an earthquake needs its data now.
    pub(super) fn data_on(&mut self, event: &Event) {
        let Event::MainWindowHidden(hidden) = event else {
            return;
        };
        self.data.hides += 1;
        let waited = std::mem::take(&mut self.data.falling_asleep);
        if !hidden {
            if waited {
                let delay = fmt_dur(SLEEP_AFTER);
                log::info!(target: "data", "視窗在 {delay} 內又被叫回，不切休眠");
            }
            return self.set_asleep(false);
        }
        if !self.data.asleep {
            let delay = fmt_dur(SLEEP_AFTER);
            log::info!(target: "data", "視窗收起：{delay} 後切成休眠模式");
        }
        self.data.falling_asleep = true;
        let hide = self.data.hides;
        self.after(SLEEP_AFTER, move |e| {
            if e.data.hides == hide {
                e.data.falling_asleep = false;
                e.set_asleep(true);
            }
        });
    }

    fn set_asleep(&mut self, asleep: bool) {
        if asleep == self.data.asleep {
            return;
        }
        self.data.asleep = asleep;
        if asleep {
            log::info!(target: "data", "休眠模式生效：rts 只收有測站觸發的資料，eew／intensity／報告照常即時");
        } else {
            log::info!(target: "data", "視窗叫回：立即切回 live 模式");
            // Frames stopped coming on purpose; the first live one is a moment away.
            self.view.panel.last_data = clock::real_now();
        }
        if let Some(stream) = &mut self.data.stream {
            stream.set_asleep(asleep);
        }
    }

    // ─── replay ─────────────────────────────────────────────────────────────

    /// A report's replay: one poll of the archives at the replay clock.
    fn poll_replay(&mut self) {
        self.data.polls += 1;
        let epoch = self.data.epoch;
        let poll = poll_archives(clock::now(), self.data.polls);
        let task = self.then(poll, move |e, second| {
            if e.data.epoch == epoch {
                e.take_second(second);
            }
        });
        self.data.asked.retain(|task| !task.is_finished());
        self.data.asked.push(task);
    }

    fn take_second(&mut self, second: Second) {
        if !self.data.pace.record(second.answered, Instant::now()) {
            return;
        }
        let payload = second.rts.as_ref().and_then(Value::as_object);
        let rts = payload.and_then(|p| rts_frame::read(p, &self.stations));

        let now = clock::real_now();
        let shown = self.active.rts.as_ref().map(|r| r.time);
        let silent = rts.is_none() && now - self.view.panel.last_data > LATE_MS;
        let time = rts.as_ref().map_or(0, |r| r.time);
        if rts.is_some() {
            self.view.panel.last_data = now;
        }
        if silent || shown.is_none_or(|shown| shown < time) {
            self.set_rts(rts);
        }
        self.process_eews(second.eew.as_ref().map(read_eews).unwrap_or_default());
        let intensity = second
            .intensity
            .as_ref()
            .and_then(intensity_feed::read_json);
        if let Some(list) = intensity {
            self.process_intensity(list);
        }
        if let Some(list) = second.lpgm.and_then(|v| Vec::<Lpgm>::deserialize(v).ok()) {
            self.process_lpgm(list);
        }
    }

    /// A file replay: the next frame, or back to live after the last.
    fn play_frame(&mut self) {
        let Some((_, path)) = self.data.frames.pop_front() else {
            return self.stop_replay();
        };
        let read = std::fs::read(&path).map_err(|e| e.to_string());
        let read = read.and_then(|b| serde_json::from_slice(&b).map_err(|e| e.to_string()));
        let frame: Value = match read {
            Ok(frame) => frame,
            Err(why) => {
                let name = path.file_name().unwrap_or_default().to_string_lossy();
                log::warn!(target: "data", "重播檔 replay/{name} 讀不出來，跳過：{why}");
                return;
            }
        };
        self.set_rts(rts_frame::read_recorded(&frame["rts"]));
        self.process_eews(read_eews(&frame["eew"]));
        let intensity = intensity_feed::read_json(&frame["intensity"]);
        self.process_intensity(intensity.unwrap_or_default());
    }

    /// The replay button of a report: starts its replay, or ends the one under way.
    pub fn replay_report(&mut self, report: &Report) {
        let same = self.data.replayed.as_ref() == Some(&report.id);
        if self.mode.replaying() {
            self.stop_replay();
        }
        if !same {
            self.start_replay(report.time - 5_000, report.id.clone());
        }
    }

    fn start_replay(&mut self, time: i64, id: String) {
        let most = REPLAY_MAX_MS / 1000;
        log::info!(target: "replay", "開始重播報告 {id}，最長 {most} 秒");
        self.switch_mode(Mode::Report, Some(time));
        self.data.replayed = Some(id.clone());
        self.emit(Event::Replay {
            active: true,
            report: Some(id),
        });
        let epoch = self.data.epoch;
        self.after(Duration::from_secs(1), move |e| e.limit_replay(epoch));
        self.refocus();
    }

    /// Read on the replay's own clock, so a machine that slept through part of
    /// the replay still leaves it at 600 s of replay.
    fn limit_replay(&mut self, epoch: u64) {
        if self.data.epoch != epoch {
            return;
        }
        if clock::now() - self.replay_start.unwrap_or(0) > REPLAY_MAX_MS {
            log::info!(target: "replay", "重播滿 {} 秒，自動結束", REPLAY_MAX_MS / 1000);
            return self.stop_replay();
        }
        self.after(Duration::from_secs(1), move |e| e.limit_replay(epoch));
    }

    pub fn stop_replay(&mut self) {
        self.switch_mode(Mode::Live, None);
        self.emit(Event::Replay {
            active: false,
            report: None,
        });
        self.refocus();
    }

    /// Once the first of the new mode's data is in, point the camera at it.
    fn refocus(&mut self) {
        let epoch = self.data.epoch;
        self.after(Duration::from_millis(1_500), move |e| {
            if e.data.epoch == epoch && !super::focus::locked() {
                e.aim_again();
            }
        });
    }

    /// The one way between live and replay, whichever replay it is. Nothing
    /// crosses the boundary: no stream or request, no domain object, alert
    /// state or per-module history (every module clears its own on
    /// [`Event::ModeReset`]), and no sound or speech.
    fn switch_mode(&mut self, mode: Mode, start: Option<i64>) {
        let at = start.map_or_else(String::new, |t| format!("，從 {} 開始", text::second(t)));
        log::info!(target: "data", "資料模式：{} → {}{at}", self.mode.name(), mode.name());
        self.data.epoch += 1;
        self.data.stream = None;
        self.data.frames.clear();
        self.data.replayed = None;
        for task in self.data.asked.drain(..) {
            task.abort();
        }
        self.mode = mode;
        self.replay_start = start;
        clock::replay_from(start);

        self.view.panel.last_data = 0;
        self.drop_active();
        self.emit(Event::ModeReset);
        self.emit(Event::Rts);
        // After the reset, so nothing its end events set off is heard either.
        log::info!(target: "audio", "停止所有音效（播放中與排隊中的）");
        self.effect(Effect::StopSounds);
        self.stop_speech();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_loop_slows_while_nothing_answers_and_eases_back() {
        let mut pace = Pace::new();
        let mut at = Instant::now();
        assert!(pace.record(false, at)); // too soon to judge
        let mut run = |got: bool| {
            at += Duration::from_secs(2);
            assert_eq!(pace.record(got, at), got);
            pace.interval
        };
        assert_eq!([run(false), run(false), run(false)], [1500, 2500, 4000]);
        assert_eq!([run(true), run(true)], [3000, 2500]);
        for _ in 0..10 {
            run(true);
        }
        assert_eq!(run(true), 1000);
        for _ in 0..20 {
            run(false);
        }
        assert_eq!(run(false), 10_000);
    }

    #[test]
    fn a_recorded_frame_is_named_by_its_time() {
        assert_eq!(frame_time("1790000000000.json"), Some(1_790_000_000_000));
        for name in [
            "0.json",
            ".json",
            "a1.json",
            "-5.json",
            "+5.json",
            "1.txt",
            "1.json.bak",
        ] {
            assert_eq!(frame_time(name), None, "{name}");
        }
        assert_eq!(frame_time("99999999999999999999.json"), None);
    }
}
