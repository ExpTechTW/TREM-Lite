//! The app's standard time. Every wall-clock reading in the app — what the
//! clock shows, a report's or an EEW's age, when data last came — goes through
//! here, never through the local clock alone.
//!
//! * [`real_now`] — the calibrated time: the local clock plus the offset
//!   measured against ExpTech's time server (ntp.rs);
//! * [`now`] — the same, or the replay's clock while a replay runs: the time
//!   the data being shown belongs to.
//!
//! When the time server does not answer at all, the realtime stream's
//! heartbeat, which carries the server's unix second, stands in
//! ([`adopt_server_time`]). Without it a clock a few minutes fast made every
//! EEW look older than 240 s, and all of them were dropped.
//!
//! Elapsed time (a timeout, a rate) is not wall-clock time: it is measured
//! with `Instant`, which a calibration never moves.

use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::{ntp, rt};

const CALIBRATE_EVERY: Duration = Duration::from_secs(600);
/// A sample whose round trip took longer than this says too little.
const MAX_RTT_MS: f64 = 1_000.0;
/// A calibration younger than this outranks the stream's heartbeat.
const TRUSTED: Duration = Duration::from_secs(30 * 60);
/// A heartbeat closer to the clock than this changes nothing.
const MAX_SKEW_MS: f64 = 5_000.0;

struct Clock {
    /// server − local, ms.
    offset: f64,
    calibrated: Option<Instant>,
    /// The replay's start on its own clock, and on the calibrated one: ms.
    replay: Option<(i64, i64)>,
}

impl Clock {
    const fn new() -> Mutex<Self> {
        Mutex::new(Self {
            offset: 0.0,
            calibrated: None,
            replay: None,
        })
    }
}

#[cfg(not(test))]
fn clock() -> std::sync::MutexGuard<'static, Clock> {
    static CLOCK: Mutex<Clock> = Clock::new();
    CLOCK.lock().unwrap_or_else(|e| e.into_inner())
}

/// Tests run side by side: each has a clock of its own.
#[cfg(test)]
fn clock() -> std::sync::MutexGuard<'static, Clock> {
    thread_local!(static CLOCK: &'static Mutex<Clock> = Box::leak(Box::new(Clock::new())));
    CLOCK.with(|c| c.lock().unwrap_or_else(|e| e.into_inner()))
}

// The time a test runs at, on its own thread.
#[cfg(test)]
thread_local!(pub static TEST: std::cell::Cell<Option<i64>> = const { std::cell::Cell::new(None) });

fn local() -> f64 {
    #[cfg(test)]
    if let Some(now) = TEST.get() {
        return now as f64;
    }
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0.0, |d| d.as_secs_f64() * 1000.0)
}

/// Calibrated wall-clock time in ms.
pub fn real_now() -> i64 {
    (local() + clock().offset) as i64
}

/// Replay-aware standard time in ms: the replay's clock during a replay.
pub fn now() -> i64 {
    let clock = clock();
    let real = (local() + clock.offset) as i64;
    match clock.replay {
        Some((start, began)) => start + (real - began),
        None => real,
    }
}

/// Starts a replay's clock at `start`, or with `None` returns to the present.
pub fn replay_from(start: Option<i64>) {
    let mut clock = clock();
    let real = (local() + clock.offset) as i64;
    clock.replay = start.map(|start| (start, real));
}

/// Measure the offset once; a failed or slow measurement keeps the last one.
async fn calibrate() {
    let measured = ntp::sync().await.and_then(|r| {
        if r.rtt_ms > MAX_RTT_MS {
            Err(format!(
                "來回 {:.0}ms，超過 {MAX_RTT_MS}ms 不採用",
                r.rtt_ms
            ))
        } else {
            Ok(r)
        }
    });
    match measured {
        Ok(r) => {
            let before = {
                let mut clock = clock();
                clock.calibrated = Some(Instant::now());
                std::mem::replace(&mut clock.offset, r.offset_ms)
            };
            log::info!(
                "校時（{}）：本機時鐘差 {:+.1}ms（上次 {before:.1}ms），來回 {:.1}ms",
                r.via,
                r.offset_ms,
                r.rtt_ms
            );
        }
        Err(e) => log::warn!("校時失敗，沿用上次的時鐘差：{e}"),
    }
}

/// Calibrate now and every [`CALIBRATE_EVERY`].
pub fn start() {
    rt::spawn(async {
        loop {
            calibrate().await;
            tokio::time::sleep(CALIBRATE_EVERY).await;
        }
    });
}

/// The server's time, from a heartbeat (`server_ms`, to the second), adopted
/// when no calibration has succeeded for [`TRUSTED`] and the clock is off by
/// more than [`MAX_SKEW_MS`]. Accurate to about a second — plenty for an EEW's
/// 240 s window.
pub fn adopt_server_time(server_ms: i64, via: &str) {
    let mut clock = clock();
    if clock.calibrated.is_some_and(|at| at.elapsed() < TRUSTED) {
        return;
    }
    let offset = server_ms as f64 - local();
    let before = clock.offset;
    if (offset - before).abs() < MAX_SKEW_MS {
        return;
    }
    clock.offset = offset;
    drop(clock);
    log::warn!(
        "校時一直失敗，改用{via}的伺服器時間：本機時鐘差 {offset:+.0}ms（原本 {before:.0}ms）"
    );
}
