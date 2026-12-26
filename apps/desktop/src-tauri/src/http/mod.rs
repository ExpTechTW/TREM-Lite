//! The single outbound HTTP path for the app.
//!
//! Every buffered request the frontend makes lands here (see
//! `packages/core/src/lib/http`). Nothing in the renderer is allowed to call
//! `fetch` directly, so this is the one place that owns:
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
//! The frontend therefore neither retries nor backs off: it asks once and gets
//! an answer, a stored one, or an error that means it.
//!
//! Long-lived responses (SSE) deliberately do *not* come through here; they
//! stay on `tauri-plugin-http`'s streaming `fetch`, since a cache has nothing
//! to offer an infinite stream. The frontend routes those through the same
//! abstraction layer via its `stream()` entry point, which asks
//! [`http_resolve`] for the node and tells [`http_report`] how it went.

mod answer;
mod cache;
mod endpoints;
mod exchange_log;
mod freshness;
pub mod proxy;
mod retry;

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};
use std::time::Instant;

use serde::Deserialize;
use tauri::State;
use tauri_plugin_http::reqwest;

use proxy::ProxyState;

/// Hosts the proxy is willing to talk to. This command bypasses the
/// `http:default` scope in `capabilities/default.json`, so the allowlist is
/// restated here — and kept to what the app actually requests through it: the
/// ExpTech APIs and map tiles, and the map glyph CDN. (A CWA report page is
/// opened in the browser and the contributors image is an `<img>`; neither
/// comes through here.)
const ALLOWED_HOSTS: &[&str] = &["*.exptech.dev", "*.exptech.com.tw", "cdn.jsdelivr.net"];

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProxyRequest {
    url: String,
    #[serde(default)]
    method: Option<String>,
    #[serde(default)]
    headers: HashMap<String, String>,
    #[serde(default)]
    timeout_ms: Option<u64>,
    /// Participate in the SQLite ETag/LRU store. Defaults to true; the 1 Hz
    /// realtime pollers pass false so their never-repeating payloads don't
    /// churn the budget.
    #[serde(default)]
    store: Option<bool>,
    /// Serve a stored copy without asking the server while it is younger than
    /// this — for content known not to change, whatever its headers say. The
    /// map tiles are the case: sent `no-store`, with a Last-Modified that moves
    /// forward every minute or so, they would otherwise download afresh on
    /// every use.
    #[serde(default)]
    max_age_ms: Option<u64>,
}

#[tauri::command]
pub async fn http_request(
    state: State<'_, ProxyState>,
    req: ProxyRequest,
) -> Result<tauri::ipc::Response, String> {
    let url = reqwest::Url::parse(&req.url).map_err(|e| format!("bad url: {e}"))?;
    if url.scheme() != "https" {
        return Err(format!("blocked scheme: {}", url.scheme()));
    }
    let host = url.host_str().unwrap_or_default().to_ascii_lowercase();
    if !host_allowed(&host) {
        return Err(format!("host not allowed: {host}"));
    }
    let started = Instant::now();
    let method = req.method.as_deref().unwrap_or("GET").to_ascii_uppercase();
    let result = state.request(&req, &method, &url, &host).await;
    exchange_log::log_exchange(&method, &req.url, started.elapsed(), &result);
    result.map(|f| f.response())
}

/// The URL a stream should open: a balanced name swapped for its pool's
/// active node, anything else unchanged. Streams stay on the plugin's `fetch`
/// (see the top of this file), so they ask here rather than go through
/// [`http_request`].
#[tauri::command]
pub fn http_resolve(state: State<'_, ProxyState>, url: String) -> Result<String, String> {
    let parsed = reqwest::Url::parse(&url).map_err(|e| format!("bad url: {e}"))?;
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    Ok(endpoints::at(&parsed, state.endpoints.route(&host)).to_string())
}

/// How a stream opened from [`http_resolve`]'s URL went, so a node that keeps
/// refusing or dropping streams is failed over like one that fails requests.
#[tauri::command]
pub fn http_report(state: State<'_, ProxyState>, url: String, ok: bool) {
    let host = reqwest::Url::parse(&url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_ascii_lowercase));
    if let Some(target) = host.and_then(|h| state.endpoints.node(&h)) {
        state.endpoints.report(target, ok);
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
        assert!(host_allowed("cdn.jsdelivr.net"));
        assert!(!host_allowed("evilexptech.dev"));
        assert!(!host_allowed("exptech.dev.example.com"));
        assert!(!host_allowed("x.cdn.jsdelivr.net"));
    }
}
