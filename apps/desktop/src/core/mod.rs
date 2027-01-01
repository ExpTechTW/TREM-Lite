//! The engine: every piece of the app's state that is not a window, on a
//! thread of its own.
//!
//! What comes in — a stream frame, an answer, a timer, a button — is a job
//! that runs on that thread with the [`Engine`]. What it means to the rest of
//! the app goes round as an [`Event`], through every module in the order of
//! [`event::HANDLERS`]. What leaves is an [`Effect`]: a new [`view::View`] to
//! draw, a sound, a notification, the camera's next place. So nothing here
//! waits for a window to be drawn, and an alert is heard whether or not there
//! is one.

pub mod clock;
pub mod event;
pub mod geo;
pub mod level;
pub mod live;
pub mod reports;
pub mod sse;
pub mod store;
pub mod text;
pub mod types;
pub mod view;

mod alert_sound;
mod attention;
mod data;
mod eew_box;
mod estimate;
mod focus;
mod intensity_feed;
mod journal;
mod lifecycle;
mod notices;
mod overlay;
mod report_book;
mod rts;
mod rts_frame;
mod sounds;
mod spoken;
mod stations;
mod updates;

#[cfg(test)]
mod tests;

use std::collections::BinaryHeap;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

use crate::config::{Config, IdleMap};
use crate::rt;
use event::Event;
pub use focus::{lock, locked};
pub use rts::PALETTE;
use types::{Coord, Eew, Intensity, Lpgm, Mode, RtsFrame, Stations};
use view::View;

/// What the engine asks of the rest of the app.
pub enum Effect {
    /// Something on screen changed.
    Show(Arc<View>),
    Camera(Camera),
    /// An event the window may be brought forward for.
    Surface {
        critical: bool,
        /// PiP may stand in while the main window is hidden.
        pip: bool,
    },
    /// The settings window makes way: what is on the map matters more.
    HideSettings,
    Enqueue(&'static str, &'static str),
    Play(&'static str),
    ClearQueue(&'static str),
    StopSounds,
    Notify {
        title: String,
        body: String,
    },
    /// Say it after what is being said, or in its place. The engine is told
    /// when it is over ([`Handle::spoken`]) if there is a `token`.
    Say {
        text: String,
        interrupt: bool,
        token: Option<u64>,
    },
    StopSpeech,
    OpenUrl(String),
    /// Restart to install a downloaded update.
    Restart,
}

/// Where the camera is to go, unless the user holds it.
#[derive(Clone, PartialEq, Debug)]
pub enum Camera {
    /// All of Taiwan.
    Home,
    /// As close as these all fit.
    Places(Vec<Coord>),
}

type Job = Box<dyn FnOnce(&mut Engine) + Send>;

/// Runs jobs on the engine's thread, from any other.
#[derive(Clone)]
pub struct Handle(Sender<Job>);

impl Handle {
    pub fn run(&self, job: impl FnOnce(&mut Engine) + Send + 'static) {
        let _ = self.0.send(Box::new(job));
    }

    /// What [`Effect::Say`] asked for is over: said, or cut off.
    pub fn spoken(&self, token: u64) {
        self.run(move |e| e.speech_over(token));
    }
}

struct Timer {
    at: Instant,
    /// Timers due together run in the order they were set.
    order: u64,
    job: Job,
}

impl PartialEq for Timer {
    fn eq(&self, other: &Self) -> bool {
        (self.at, self.order) == (other.at, other.order)
    }
}
impl Eq for Timer {}
impl PartialOrd for Timer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Timer {
    /// The earliest is the greatest, which is what a `BinaryHeap` gives first.
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (other.at, other.order).cmp(&(self.at, self.order))
    }
}

/// What came with the last frames, and how the alert has gone.
#[derive(Default)]
struct Active {
    eews: Vec<Eew>,
    intensity: Vec<Intensity>,
    lpgm: Vec<Lpgm>,
    rts: Option<Arc<RtsFrame>>,
    /// Detection boxes are out: an earthquake is being detected.
    rts_alert: bool,
    last_rts_alert: i64,
    /// Where the triggered stations are, during an alert.
    triggered: Vec<Coord>,
}

pub struct Engine {
    handle: Handle,
    out: Box<dyn FnMut(Effect) + Send>,
    timers: BinaryHeap<Timer>,
    timers_set: u64,
    quit: bool,
    repeats: crate::logging::Repeats,

    pub config: Arc<Config>,
    mode: Mode,
    /// Where the replay under way started, ms.
    replay_start: Option<i64>,
    active: Active,
    /// Hex-id stations of the rts.v1 feed (stations.rs).
    pub stations: Arc<Stations>,
    /// Decimal-id stations of the older network, still named by lpgm reports.
    legacy_stations: Arc<Stations>,
    main_hidden: bool,
    view: View,
    shown: Arc<View>,

    data: data::Data,
    seen: lifecycle::Seen,
    alert_sound: alert_sound::AlertSound,
    eew_box: eew_box::EewBox,
    estimate: estimate::Estimate,
    focus: focus::Focus,
    journal: journal::Journal,
    overlay: overlay::Overlay,
    reports: reports::Reports,
    rts: rts::Rts,
    spoken: spoken::Spoken,
    updates: updates::Updates,

    /// Every event that went round, for the tests.
    #[cfg(test)]
    heard: Vec<String>,
}

impl Engine {
    fn new(
        handle: Handle,
        out: Box<dyn FnMut(Effect) + Send>,
        config: Arc<Config>,
        hidden: bool,
    ) -> Self {
        Self {
            handle,
            out,
            timers: BinaryHeap::new(),
            timers_set: 0,
            quit: false,
            repeats: Default::default(),
            config,
            mode: Mode::Live,
            replay_start: None,
            active: Active::default(),
            stations: Arc::default(),
            legacy_stations: Arc::default(),
            main_hidden: hidden,
            view: View::default(),
            shown: Arc::default(),
            data: data::Data::new(hidden),
            seen: Default::default(),
            alert_sound: Default::default(),
            eew_box: Default::default(),
            estimate: Default::default(),
            focus: Default::default(),
            journal: Default::default(),
            overlay: Default::default(),
            reports: Default::default(),
            rts: Default::default(),
            spoken: Default::default(),
            updates: Default::default(),
            #[cfg(test)]
            heard: Vec::new(),
        }
    }

    /// Starts the engine. `hidden`: the main window starts in the tray. `out`
    /// runs on the engine's thread and must not wait for it.
    pub fn start(
        out: impl FnMut(Effect) + Send + 'static,
        config: Arc<Config>,
        hidden: bool,
    ) -> Handle {
        let (tx, rx) = channel();
        let handle = Handle(tx);
        let engine = Self::new(handle.clone(), Box::new(out), config, hidden);
        std::thread::Builder::new()
            .name("trem-engine".into())
            .spawn(move || engine.run(rx))
            .expect("failed to start the engine");
        handle
    }

    fn run(mut self, jobs: Receiver<Job>) {
        self.boot();
        while !self.quit {
            self.run_due();
            self.publish();
            let next = match self.timers.peek() {
                Some(timer) => {
                    jobs.recv_timeout(timer.at.saturating_duration_since(Instant::now()))
                }
                None => jobs.recv().map_err(RecvTimeoutError::from),
            };
            match next {
                Ok(job) => {
                    self.guarded("job", |e| job(e));
                    // What came together is shown together.
                    while let Ok(job) = jobs.try_recv() {
                        self.guarded("job", |e| job(e));
                    }
                }
                Err(RecvTimeoutError::Timeout) => {}
                Err(RecvTimeoutError::Disconnected) => break,
            }
        }
    }

    fn boot(&mut self) {
        self.stations_start();
        self.focus_start();
        self.eew_box_start();
        self.reports_start();
        self.spoken_start();
        self.data_start();
    }

    fn run_due(&mut self) {
        while self.timers.peek().is_some_and(|t| t.at <= Instant::now()) {
            let timer = self.timers.pop().expect("just seen");
            self.guarded("timer", |e| (timer.job)(e));
        }
    }

    /// One module failing costs only that module's work: the panic is in the
    /// log with its backtrace, and the rest carry on.
    fn guarded(&mut self, what: &str, work: impl FnOnce(&mut Self)) {
        let run = std::panic::AssertUnwindSafe(|| work(self));
        if std::panic::catch_unwind(run).is_err() {
            if let Some(again) = self.repeats.again(what) {
                log::error!(target: "event", "處理 {what} 時出錯，其他模組照常{again}");
            }
        }
    }

    // ─── what every module uses ─────────────────────────────────────────────

    fn effect(&mut self, effect: Effect) {
        (self.out)(effect);
    }

    /// Tell every module, in order. An event emitted while another is going
    /// round goes round at once, inside it.
    fn emit(&mut self, event: Event) {
        #[cfg(test)]
        self.heard.extend(tests::written(&event));
        for (name, handler) in event::HANDLERS {
            self.guarded(name, |e| handler(e, &event));
        }
    }

    fn after(&mut self, delay: Duration, job: impl FnOnce(&mut Self) + Send + 'static) {
        self.timers_set += 1;
        self.timers.push(Timer {
            at: Instant::now() + delay,
            order: self.timers_set,
            job: Box::new(job),
        });
    }

    fn every(&mut self, period: Duration, tick: fn(&mut Self)) {
        self.after(period, move |e| {
            e.every(period, tick);
            tick(e);
        });
    }

    /// Wait for `future` on the network's threads, then go on with its answer.
    fn then<T: Send + 'static>(
        &self,
        future: impl std::future::Future<Output = T> + Send + 'static,
        next: impl FnOnce(&mut Self, T) + Send + 'static,
    ) -> tokio::task::JoinHandle<()> {
        let handle = self.handle.clone();
        rt::spawn(async move {
            let answer = future.await;
            handle.run(move |e| next(e, answer));
        })
    }

    /// What the map shows between earthquakes; `None` while one holds it.
    ///
    /// Something does while any of these is true: an intensity report or
    /// long-period report is over the towns, any EEW is active, a replay runs,
    /// or stations triggered in the last 15 s.
    fn idle(&self) -> Option<IdleMap> {
        // Without station data there is no alert to measure those 15 s from.
        let rts = self.active.rts.as_ref();
        let held = self.overlay.shown()
            || !self.active.eews.is_empty()
            || self.mode.replaying()
            || rts.is_some_and(|r| r.time - self.active.last_rts_alert < 15_000);
        (!held).then(|| self.config.idle_map())
    }

    // ─── what the windows ask ───────────────────────────────────────────────

    pub fn quit(&mut self) {
        self.quit = true;
    }

    /// The main window was hidden (tray, minimised) or shown again.
    pub fn set_main_hidden(&mut self, hidden: bool) {
        if hidden != self.main_hidden {
            self.main_hidden = hidden;
            self.emit(Event::MainWindowHidden(hidden));
        }
    }

    /// The settings were saved.
    pub fn set_config(&mut self, config: Arc<Config>) {
        let before = std::mem::replace(&mut self.config, config);
        if before.idle_map() != self.config.idle_map() && self.idle().is_some() {
            // An earthquake keeps its picture; the next idle frame takes the new choice.
            self.resend_rts();
        }
        self.focus_config_changed(&before);
        if before.station() != self.config.station() {
            self.view.panel.station = None;
        }
    }
}
