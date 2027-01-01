//! The single outbound HTTP path for the app.
//!
//! Every request the app makes lands here ([`request`], [`json`]), apart from
//! a stream's and a download's, which take their client from [`client`]. So
//! this is the one place that owns:
//!
//! * **gzip** — reqwest is built with `.gzip(true)`, which adds
//!   `Accept-Encoding: gzip` to every request and transparently decodes the
//!   response. Bodies are then re-compressed at maximum level for storage.
//! * **ETag revalidation** — a stored validator is replayed as `If-None-Match`
//!   / `If-Modified-Since`; a 304 costs one set of headers instead of a body.
//! * **Freshness** — while a stored copy is younger than the server's
//!   `max-age`, or the caller's `max_age_ms` for content it knows does not
//!   change, it is served without asking the server at all.
//! * **LRU persistence** — see [`cache`].
//! * **Stale-on-error** — if the network fails outright but we hold a cached
//!   body, the app gets the stale copy rather than nothing.
//! * **Regional routing** — a DNS-balanced ExpTech name is sent to its pool's
//!   healthy regional node instead (see [`endpoints`]).
//! * **Retries** — no answer, a 5xx or a 429 is tried again, up to
//!   [`retry::MAX_ATTEMPTS`] times within the caller's timeout: at once on another
//!   healthy node when there is one, else after an exponential backoff.
//! * **Rate limits** — a 429 or 503 with `Retry-After` cools its host down for
//!   that long: meanwhile a stored copy is served as it is, and a request
//!   without one waits the cooldown out if its timeout allows. At most
//!   [`retry::HOST_CONCURRENCY`] requests go to one host at a time, which smooths a
//!   burst of map tiles into a steady stream.
//! * **Single flight** — identical cacheable requests in flight at once share
//!   one exchange.
//!
//! A caller therefore neither retries nor backs off: it asks once and gets
//! an answer, a stored one, or an error that means it.
//!
//! Long-lived responses (SSE, src/core/sse.rs) deliberately do *not* go
//! through the cache, which has nothing to offer an infinite stream. They ask
//! [`resolve`] for the node to open and tell [`report`] how it went.

mod answer;
mod cache;
mod endpoints;
mod exchange_log;
mod freshness;
mod proxy;
mod retry;

use std::sync::{Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

use reqwest::Url;

pub use answer::Fetched;
use proxy::ProxyState;

/// Hosts the proxy is willing to talk to: the ExpTech APIs and map tiles. (A
/// CWA report page is opened in the browser and does not come through here.)
const ALLOWED_HOSTS: &[&str] = &["*.exptech.dev", "*.exptech.com.tw"];

/// What the servers know the app by.
const USER_AGENT: &str = concat!("TREM-Lite/", env!("CARGO_PKG_VERSION"));

static PROXY: OnceLock<ProxyState> = OnceLock::new();

/// How a request goes out. The default is a cacheable GET with 10 s to answer.
#[derive(Clone, Copy)]
pub struct Options {
    pub timeout: Duration,
    /// Participate in the SQLite ETag/LRU store. The 1 Hz realtime pollers
    /// turn it off so their never-repeating payloads don't churn the budget.
    pub store: bool,
    /// Serve a stored copy without asking the server while it is younger than
    /// this — for content known not to change, whatever its headers say. The
    /// map tiles are the case: sent `no-store`, with a Last-Modified that moves
    /// forward every minute or so, they would otherwise download afresh on
    /// every use.
    pub max_age: Option<Duration>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            timeout: Duration::from_secs(10),
            store: true,
            max_age: None,
        }
    }
}

impl Options {
    pub fn timeout_ms(ms: u64) -> Self {
        Self {
            timeout: Duration::from_millis(ms),
            ..Self::default()
        }
    }

    /// For answers that are never the same twice.
    pub fn no_store(mut self) -> Self {
        self.store = false;
        self
    }

    pub fn max_age(mut self, age: Duration) -> Self {
        self.max_age = Some(age);
        self
    }
}

/// Opens the cache and starts probing the regional nodes. If the database
/// cannot be opened the app must still run, so a failure only logs, and every
/// request then fails.
pub fn init() {
    match ProxyState::new() {
        Ok(proxy) => {
            let _ = PROXY.set(proxy);
        }
        Err(e) => log::error!("http proxy unavailable: {e}"),
    }
}

/// A client with the app's TLS and user agent. `timeout` covers a whole
/// request, body included; a stream passes none.
pub fn client(timeout: Option<Duration>) -> Result<reqwest::Client, String> {
    let mut builder = client_builder();
    if let Some(timeout) = timeout {
        builder = builder.timeout(timeout);
    }
    builder.build().map_err(|e| e.to_string())
}

/// reqwest is built without a crypto provider (Cargo.toml); this names it.
fn client_builder() -> reqwest::ClientBuilder {
    static PROVIDER: std::sync::Once = std::sync::Once::new();
    // ring, not aws-lc-rs: it has no post-quantum key exchange, which nothing
    // here needs, and builds without cmake or an assembler on every target.
    #[allow(deprecated)]
    PROVIDER.call_once(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    reqwest::Client::builder().user_agent(USER_AGENT)
}

/// The URL to dial for `url`: itself, except in a development build run with
/// `TREM_MOCK=http://127.0.0.1:PORT`, where `https://host/path` becomes
/// `$TREM_MOCK/host/path`. That is how the app is run against recorded or
/// made-up data (docs/testing.md).
pub fn dial(url: &str) -> String {
    #[cfg(debug_assertions)]
    {
        static MOCK: OnceLock<Option<String>> = OnceLock::new();
        let mock = MOCK.get_or_init(|| std::env::var("TREM_MOCK").ok().filter(|v| !v.is_empty()));
        if let (Some(mock), Some(rest)) = (mock, url.strip_prefix("https://")) {
            return format!("{}/{rest}", mock.trim_end_matches('/'));
        }
    }
    url.to_string()
}

/// A buffered GET.
pub async fn request(url: &str, options: Options) -> Result<Fetched, String> {
    let proxy = PROXY.get().ok_or("http proxy unavailable")?;
    let parsed = Url::parse(url).map_err(|e| format!("bad url: {e}"))?;
    if parsed.scheme() != "https" {
        return Err(format!("blocked scheme: {}", parsed.scheme()));
    }
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    if !host_allowed(&host) {
        return Err(format!("host not allowed: {host}"));
    }
    let started = Instant::now();
    let result = proxy.request(url, &parsed, &host, options).await;
    exchange_log::log_exchange("GET", url, started.elapsed(), &result);
    result
}

/// A buffered GET read as JSON; `None` for any failure, which is in the log.
pub async fn json(url: &str, options: Options) -> Option<serde_json::Value> {
    let answer = request(url, options).await.ok()?;
    if !answer.ok() {
        return None;
    }
    serde_json::from_slice(&answer.body).ok()
}

/// The URL a stream should open: a balanced name swapped for its pool's
/// active node, anything else unchanged.
pub fn resolve(url: &str) -> String {
    let (Some(proxy), Ok(parsed)) = (PROXY.get(), Url::parse(url)) else {
        return url.to_string();
    };
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    endpoints::at(&parsed, proxy.endpoints.route(&host)).to_string()
}

/// How a stream opened from [`resolve`]'s URL went, so a node that keeps
/// refusing or dropping streams is failed over like one that fails requests.
pub fn report(url: &str, ok: bool) {
    let Some(proxy) = PROXY.get() else { return };
    let host = Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
    if let Some(target) = host.and_then(|h| proxy.endpoints.node(&h)) {
        proxy.endpoints.report(target, ok);
    }
}

fn host_allowed(host: &str) -> bool {
    ALLOWED_HOSTS.iter().any(|pattern| {
        match pattern.strip_prefix("*.") {
            // `*.example.com` covers sub.example.com and example.com itself.
            Some(suffix) => host
                .strip_suffix(suffix)
                .is_some_and(|rest| rest.is_empty() || rest.ends_with('.')),
            None => host == *pattern,
        }
    })
}

/// Every critical section in this module is a map lookup or insert, or a few
/// field writes; a panic in one cannot leave anything half-written in a way
/// worth refusing to read.
fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_listed_hosts_and_their_subdomains_are_allowed() {
        assert!(host_allowed("exptech.dev"));
        assert!(host_allowed("api.core-tnn1.exptech.dev"));
        assert!(!host_allowed("evilexptech.dev"));
        assert!(!host_allowed("exptech.dev.example.com"));
        assert!(!host_allowed("cdn.jsdelivr.net"));
    }
}
