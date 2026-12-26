//! When a request is tried again, and how a host is spared: the tries and the
//! backoff between them, rate-limit cooldowns, and how much goes to one host
//! at a time.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use tauri_plugin_http::reqwest::Response;
use tokio::sync::Semaphore;

use super::lock;

/// Tries per request, the first included.
pub const MAX_ATTEMPTS: u32 = 3;
/// The first backoff; each retry on the same node waits twice the last.
const BACKOFF_BASE: Duration = Duration::from_millis(300);
/// A `Retry-After` longer than this is capped: the app polls on its own.
const MAX_COOLDOWN: Duration = Duration::from_secs(60);
/// Requests in flight to one host at a time.
const HOST_CONCURRENCY: usize = 8;

/// No answer at all, a 5xx or a 429: worth another try, and a stored copy
/// beats it.
pub fn failed(result: &Result<Response, String>) -> bool {
    !result.as_ref().is_ok_and(|r| {
        let status = r.status().as_u16();
        status < 500 && status != 429
    })
}

/// How long a 429 or 503 asks to be left alone: its `Retry-After`, in seconds
/// (the HTTP-date form is not sent by ExpTech).
pub fn asked_to_wait(res: &Response) -> Option<Duration> {
    if !matches!(res.status().as_u16(), 429 | 503) {
        return None;
    }
    let secs = res.headers().get("retry-after")?.to_str().ok()?;
    secs.trim().parse().ok().map(Duration::from_secs)
}

/// The wait after a failed `attempt` (from 1), a tenth of it either way, so
/// clients that failed together do not retry together.
pub fn backoff(attempt: u32) -> Duration {
    let wait = BACKOFF_BASE * 2u32.pow(attempt - 1);
    let spread = wait.as_millis() as u64 / 5;
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |t| t.subsec_nanos());
    wait + Duration::from_millis(u64::from(nanos) % spread) - Duration::from_millis(spread / 2)
}

/// What the proxy keeps per upstream host.
#[derive(Default)]
pub struct Hosts {
    /// Hosts that asked to be left alone (429 / 503 + Retry-After), until when.
    cooldown: Mutex<HashMap<String, Instant>>,
    /// One gate per host, HOST_CONCURRENCY wide.
    gates: Mutex<HashMap<String, Arc<Semaphore>>>,
}

impl Hosts {
    pub fn gate(&self, host: &str) -> Arc<Semaphore> {
        let mut gates = lock(&self.gates);
        // Looked up by `&str` first: the key is allocated once per host, not
        // once per request.
        if let Some(gate) = gates.get(host) {
            return gate.clone();
        }
        let gate = Arc::new(Semaphore::new(HOST_CONCURRENCY));
        gates.insert(host.to_string(), gate.clone());
        gate
    }

    /// How much of `host`'s cooldown is left, if it is cooling down.
    pub fn cooling(&self, host: &str) -> Option<Duration> {
        let until = *lock(&self.cooldown).get(host)?;
        until.checked_duration_since(Instant::now())
    }

    pub fn cool_down(&self, host: &str, wait: Duration) {
        lock(&self.cooldown).insert(host.to_string(), Instant::now() + wait.min(MAX_COOLDOWN));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_backoff_doubles_and_stays_within_a_tenth() {
        for (attempt, base) in [(1, 300), (2, 600)] {
            let wait = backoff(attempt).as_millis();
            assert!((base * 9 / 10..base * 11 / 10).contains(&wait), "{wait}");
        }
    }
}
