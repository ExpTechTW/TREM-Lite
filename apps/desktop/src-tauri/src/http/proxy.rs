//! The proxy itself: one request from the cache or the network to its answer.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tauri::Manager;
use tauri_plugin_http::reqwest::{self, Method, Response, StatusCode, Url};
use tokio::sync::OnceCell;

use super::answer::Fetched;
use super::cache::{gunzip, now_ms, CacheEntry, HttpCache, StoredResponse};
use super::endpoints::{at, Endpoints, Target};
use super::freshness::{fresh, kept_headers};
use super::retry::{asked_to_wait, backoff, failed, Hosts, MAX_ATTEMPTS};
use super::{lock, ProxyRequest};
use crate::logging::fmt_dur;

const DEFAULT_TIMEOUT_MS: u64 = 10_000;

/// One cacheable request in flight, and what it came to.
type Flight = Arc<OnceCell<Result<Fetched, String>>>;

pub struct ProxyState {
    client: reqwest::Client,
    /// The cache is internally concurrent (reader pool + writer thread), so it
    /// needs no outer lock — see [`super::cache`]. Reads still run on the
    /// blocking pool because a pooled SQLite query and the gzip round trip are
    /// synchronous work that must not sit on a tokio worker: doing so once
    /// starved the executor badly enough to delay map-ready by 30 s.
    cache: Arc<HttpCache>,
    pub(super) endpoints: Arc<Endpoints>,
    hosts: Hosts,
    /// Cacheable requests in flight, by cache key: callers of the same one share it.
    inflight: Mutex<HashMap<String, Flight>>,
}

impl ProxyState {
    /// Opens the cache and starts probing the regional nodes.
    pub fn new(app: &tauri::AppHandle) -> Result<Self, String> {
        let dir = app
            .path()
            .app_cache_dir()
            .map_err(|e| format!("no cache dir: {e}"))?;
        let cache = HttpCache::open(&dir.join("http-cache.sqlite"))?;

        let client = reqwest::Client::builder()
            // Forces `Accept-Encoding: gzip` and transparent decoding.
            .gzip(true)
            .user_agent(concat!("TREM-Lite/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|e| e.to_string())?;

        let state = Self::with(client, cache);
        state.endpoints.start();
        Ok(state)
    }

    fn with(client: reqwest::Client, cache: HttpCache) -> Self {
        Self {
            endpoints: Arc::new(Endpoints::new(client.clone())),
            client,
            cache: Arc::new(cache),
            hosts: Hosts::default(),
            inflight: Mutex::default(),
        }
    }

    /// A checked request: the in-flight table, then [`Exchange::run`].
    /// `method` is the request's, upper-cased; `host` is `url`'s, lower-cased.
    pub(super) async fn request(
        &self,
        req: &ProxyRequest,
        method: &str,
        url: &Url,
        host: &str,
    ) -> Result<Fetched, String> {
        // Only idempotent, body-less methods are ever cacheable.
        let store = req.store.unwrap_or(true) && (method == "GET" || method == "HEAD");
        let key = format!("{method} {}", req.url);
        let timeout = Duration::from_millis(req.timeout_ms.unwrap_or(DEFAULT_TIMEOUT_MS));
        // The timeout runs from the moment the exchange starts.
        let exchange = || Exchange {
            state: self,
            req,
            method,
            url,
            host,
            key: &key,
            store,
            deadline: Instant::now() + timeout,
        };

        if !store {
            return exchange().run().await;
        }
        // A cacheable request joins one already in flight, or becomes it.
        let cell = lock(&self.inflight).entry(key.clone()).or_default().clone();
        cell.get_or_init(|| exchange().run()).await;
        {
            let mut inflight = lock(&self.inflight);
            if inflight.get(&key).is_some_and(|c| Arc::ptr_eq(c, &cell)) {
                inflight.remove(&key);
            }
        }
        // The last caller out takes the answer as it is; any other gets a copy.
        // Most requests are their flight's only caller, so most copy nothing.
        match Arc::try_unwrap(cell) {
            Ok(cell) => cell.into_inner(),
            Err(cell) => cell.get().cloned(),
        }
        .expect("get_or_init has set the cell")
    }
}

/// One request on its way to an answer, and what every step of it needs.
struct Exchange<'a> {
    state: &'a ProxyState,
    req: &'a ProxyRequest,
    method: &'a str,
    /// As the caller wrote it. A regional node may answer in its host's place.
    url: &'a Url,
    host: &'a str,
    /// The cache key: the caller's URL, so both nodes of a pool share one
    /// entry. Their validators differ, which costs a full answer — never a
    /// wrong one — the first time the other node serves it.
    key: &'a str,
    /// Whether the cache takes part.
    store: bool,
    deadline: Instant,
}

impl Exchange<'_> {
    /// From the cache or the network, retried as the top of [`super`] says.
    async fn run(self) -> Result<Fetched, String> {
        let url = &self.req.url;
        // The stored validator, read before touching the network.
        let mut cached = self.stored().await;

        // Still fresh: no request at all.
        if cached
            .as_ref()
            .is_some_and(|entry| fresh(entry, self.req.max_age_ms, now_ms()))
        {
            let via = "本機副本，仍新鮮，沒發請求";
            if let Some(f) = self.replay(&mut cached, url, false, via).await {
                return Ok(f);
            }
        }

        // A host cooling down: its stored copy, or a wait the timeout allows.
        if let Some(wait) = self.state.hosts.cooling(self.host) {
            let via = "過期副本，上游要求暫停中";
            if let Some(f) = self.replay(&mut cached, url, true, via).await {
                return Ok(f);
            }
            self.wait_out(wait).await?;
        }

        let method =
            Method::from_bytes(self.method.as_bytes()).map_err(|e| format!("bad method: {e}"))?;
        let (result, target) = self.ask(&method, cached.as_ref()).await;

        // No usable answer — none at all, or a 5xx / 429 the retries did not get
        // past: a stale body beats no body. The failed answer is passed on only
        // when there is nothing stored.
        if failed(&result) {
            let via = "過期副本，上游沒有可用的回應";
            if let Some(f) = self.replay(&mut cached, url, true, via).await {
                return Ok(f);
            }
        }
        let response = result?;
        if response.status() == StatusCode::NOT_MODIFIED {
            let url = response.url().to_string();
            return self.not_modified(&method, &mut cached, &url, target).await;
        }
        self.read(response).await
    }

    fn time_left(&self) -> Duration {
        self.deadline.saturating_duration_since(Instant::now())
    }

    /// Read the cache row on the blocking pool. Concurrent calls use separate
    /// pooled connections, so tile bursts revalidate in parallel.
    async fn stored(&self) -> Option<CacheEntry> {
        if !self.store {
            return None;
        }
        let cache = self.state.cache.clone();
        let key = self.key.to_string();
        tauri::async_runtime::spawn_blocking(move || cache.get(&key))
            .await
            .ok()
            .flatten()
    }

    /// Serve the stored row, if there is one: bump its LRU position and
    /// decompress it. None when the stored body does not decode — and that row
    /// is dropped, so it cannot keep earning 304s. Either way it is taken out
    /// of `cached`: its validators are not sent for a body that is gone.
    ///
    /// `touch` is a channel send that returns at once; only the gunzip needs the
    /// blocking pool, and it runs in parallel with every other in-flight replay.
    async fn replay(
        &self,
        cached: &mut Option<CacheEntry>,
        url: &str,
        stale: bool,
        via: &'static str,
    ) -> Option<Fetched> {
        let CacheEntry {
            status,
            headers,
            body_gz,
            ..
        } = cached.take()?;
        self.state.cache.touch(self.key);
        let decoded = tauri::async_runtime::spawn_blocking(move || gunzip(&body_gz))
            .await
            .ok()
            .flatten();
        let Some(body) = decoded else {
            log::warn!("本機副本無法解壓，捨棄這筆快取：{}", self.key);
            self.state.cache.forget(self.key);
            return None;
        };
        Some(Fetched {
            status,
            url: url.to_string(),
            headers,
            body: Arc::new(body),
            from_cache: true,
            stale,
            via,
        })
    }

    /// Waits for the host's cooldown to end, unless the timeout ends first.
    async fn wait_out(&self, cooldown: Duration) -> Result<(), String> {
        if Instant::now() + cooldown >= self.deadline {
            return Err(format!(
                "rate limited by {} for {} s",
                self.host,
                cooldown.as_secs().max(1)
            ));
        }
        tokio::time::sleep(cooldown).await;
        Ok(())
    }

    /// Asks upstream, up to [`MAX_ATTEMPTS`] times. The last answer or error,
    /// and the node it came from.
    async fn ask(
        &self,
        method: &Method,
        validators: Option<&CacheEntry>,
    ) -> (Result<Response, String>, Option<Target>) {
        let mut target = self.state.endpoints.route(self.host);
        let mut result = Err("no attempt".into());
        for attempt in 1..=MAX_ATTEMPTS {
            let left = self.time_left();
            if left.is_zero() {
                break;
            }
            // The host `at` puts in the URL.
            let upstream = target.map_or(self.host, |t| t.host);
            // Held to the end of the attempt, the backoff after it included.
            let gate = self.state.hosts.gate(upstream);
            let Ok(_permit) = tokio::time::timeout(left, gate.acquire_owned()).await else {
                result = Err(format!("timed out waiting for {upstream}"));
                break;
            };
            result = self.send(method, at(self.url, target), validators).await;
            let cooldown = self.note(target, upstream, &result);
            if !failed(&result) {
                break;
            }

            let url = &self.req.url;
            let why = match &result {
                Ok(r) => format!("HTTP {}", r.status().as_u16()),
                Err(e) => e.clone(),
            };
            if attempt == MAX_ATTEMPTS {
                log::warn!("{upstream} 第 {attempt} 次仍然 {why}，放棄：{url}");
                break;
            }
            // Next: another healthy node at once, else this one after a backoff.
            if let Some(next) = target.and_then(|t| self.state.endpoints.alternative(t)) {
                log::warn!(
                    "{upstream} 第 {attempt} 次 {why}，改走 {}：{url}",
                    next.host
                );
                target = Some(next);
                continue;
            }
            let wait = cooldown.unwrap_or_else(|| backoff(attempt));
            if Instant::now() + wait >= self.deadline {
                log::warn!("{upstream} 第 {attempt} 次 {why}，剩下的時間不夠再試：{url}");
                break;
            }
            log::warn!(
                "{upstream} 第 {attempt} 次 {why}，{} 後重試：{url}",
                fmt_dur(wait)
            );
            tokio::time::sleep(wait).await;
        }
        (result, target)
    }

    /// One request, within the time left.
    async fn send(
        &self,
        method: &Method,
        url: Url,
        validators: Option<&CacheEntry>,
    ) -> Result<Response, String> {
        let mut request = self
            .state
            .client
            .request(method.clone(), url)
            .timeout(self.time_left());
        for (name, value) in &self.req.headers {
            // Never let a caller hand-set Accept-Encoding: doing so switches
            // reqwest out of transparent decoding and we would store junk.
            if name.eq_ignore_ascii_case("accept-encoding") {
                continue;
            }
            request = request.header(name, value);
        }
        if let Some(entry) = validators {
            if let Some(etag) = &entry.etag {
                request = request.header("If-None-Match", etag);
            }
            if let Some(lm) = &entry.last_modified {
                request = request.header("If-Modified-Since", lm);
            }
        }
        request.send().await.map_err(|e| {
            if e.is_timeout() {
                format!("timed out: {e}")
            } else {
                format!("network error: {e}")
            }
        })
    }

    /// Tells the pool how its node did, and starts the cooldown `upstream`
    /// asks for, if it does.
    fn note(
        &self,
        target: Option<Target>,
        upstream: &str,
        result: &Result<Response, String>,
    ) -> Option<Duration> {
        let response = result.as_ref().ok();
        if let Some(target) = target {
            // A 429 is a working node asking to slow down, not a dead one.
            let works = response.is_some_and(|r| r.status().as_u16() < 500);
            self.state.endpoints.report(target, works);
        }
        let response = response?;
        let wait = asked_to_wait(response)?;
        self.state.hosts.cool_down(upstream, wait);
        log::warn!(
            "{upstream} 回 HTTP {} 要求放慢：{} 內不再送請求",
            response.status().as_u16(),
            fmt_dur(wait)
        );
        Some(wait)
    }

    /// 304: the stored body is still current. Its freshness starts over; bump
    /// its LRU position and replay it. A body that does not decode is dropped
    /// and fetched once with no validator — left in place, the same ETag would
    /// 304 forever. A second 304 is not asked again.
    async fn not_modified(
        &self,
        method: &Method,
        cached: &mut Option<CacheEntry>,
        url: &str,
        target: Option<Target>,
    ) -> Result<Fetched, String> {
        if cached.is_some() {
            self.state.cache.validated(self.key);
            let via = "304 沒變，用本機副本";
            if let Some(f) = self.replay(cached, url, false, via).await {
                return Ok(f);
            }
            if !self.time_left().is_zero() {
                let again = self.send(method, at(self.url, target), None).await?;
                if again.status() != StatusCode::NOT_MODIFIED {
                    return self.read(again).await;
                }
            }
        }
        Err("304 without a usable cached body".into())
    }

    /// Headers and body of a network response, stored when it is a cacheable 200.
    async fn read(&self, response: Response) -> Result<Fetched, String> {
        let status = response.status().as_u16();
        let url = response.url().to_string();
        let headers = kept_headers(response.headers());
        // Into a Vec without a copy whenever reqwest's buffer is no longer shared;
        // then one allocation for the renderer and the cache writer both.
        let body = Arc::new(Vec::from(
            response
                .bytes()
                .await
                .map_err(|e| format!("body error: {e}"))?,
        ));

        if self.store && status == 200 {
            self.keep(StoredResponse {
                key: self.key.to_string(),
                url: self.req.url.clone(),
                status,
                etag: headers.get("etag").cloned(),
                last_modified: headers.get("last-modified").cloned(),
                headers: headers.clone(),
                body: Arc::clone(&body),
            });
        }

        Ok(Fetched {
            status,
            url,
            headers,
            body,
            from_cache: false,
            stale: false,
            via: "網路",
        })
    }

    /// Compress and store without blocking the response.
    ///
    /// Detached on purpose: the renderer already has the bytes, so making it wait
    /// for max-level deflate would put cache maintenance on the critical path of
    /// every tile. Compression happens here, on the blocking pool, so it spreads
    /// across cores; the writer thread then only does I/O.
    fn keep(&self, res: StoredResponse) {
        let cache = self.state.cache.clone();
        tauri::async_runtime::spawn_blocking(move || cache.put(res.compress()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A plain-HTTP server answering from `reply` (by request count), and a
    /// proxy whose client reaches it at http://test.exptech.dev and at both
    /// core API nodes. Requests go through `request`, past the https/allow-list
    /// check.
    fn server(
        name: &str,
        reply: impl Fn(usize, &str) -> String + Send + Sync + 'static,
    ) -> (ProxyState, Arc<AtomicUsize>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = listener.local_addr().unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = hits.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming() {
                let Ok(mut stream) = stream else { continue };
                let n = counter.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let len = stream.read(&mut buf).unwrap_or(0);
                let request = String::from_utf8_lossy(&buf[..len]).to_string();
                let _ = stream.write_all(reply(n, &request).as_bytes());
            }
        });
        let db =
            std::env::temp_dir().join(format!("trem-proxy-{name}-{}.sqlite", std::process::id()));
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", db.display()));
        }
        let cache = HttpCache::open(&db).unwrap();
        // no_proxy: a system proxy would take the request away from the server.
        let client = reqwest::Client::builder()
            .resolve("test.exptech.dev", addr)
            .resolve("api.core-tnn1.exptech.dev", addr)
            .resolve("api.core-tyo1.exptech.dev", addr)
            .no_proxy()
            .build()
            .unwrap();
        (ProxyState::with(client, cache), hits)
    }

    fn to(path: &str) -> ProxyRequest {
        ProxyRequest {
            url: format!("http://test.exptech.dev{path}"),
            method: None,
            headers: HashMap::new(),
            timeout_ms: Some(5_000),
            store: Some(true),
            max_age_ms: None,
        }
    }

    async fn send(state: &ProxyState, req: ProxyRequest) -> Result<Fetched, String> {
        let url = Url::parse(&req.url).unwrap();
        let host = url.host_str().unwrap();
        state.request(&req, "GET", &url, host).await
    }

    async fn get(state: &ProxyState, path: &str) -> Result<Fetched, String> {
        send(state, to(path)).await
    }

    fn http(status: &str, extra: &str, body: &str) -> String {
        format!(
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n{extra}\r\n{body}",
            body.len()
        )
    }

    #[test]
    fn a_5xx_is_retried_with_backoff() {
        let (state, hits) = server("retry", |n, _| {
            if n < 2 {
                http("503 Service Unavailable", "", "busy")
            } else {
                http("200 OK", "", "ok")
            }
        });
        let got = tauri::async_runtime::block_on(get(&state, "/a")).unwrap();
        assert_eq!((got.status, got.body.as_slice()), (200, &b"ok"[..]));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_failed_node_hands_over_to_the_other_at_once() {
        let (state, hits) = server("failover", |_, req| {
            if req.contains("api.core-tnn1.exptech.dev") {
                http("503 Service Unavailable", "", "busy")
            } else {
                http("200 OK", "", "ok")
            }
        });
        let mut req = to("");
        req.url = "http://api.core.exptech.dev/f".into();
        // Too short for a backoff: only a handover without one can succeed.
        req.timeout_ms = Some(250);
        let got = tauri::async_runtime::block_on(send(&state, req)).unwrap();
        assert_eq!((got.status, got.body.as_slice()), (200, &b"ok"[..]));
        assert_eq!(got.url, "http://api.core-tyo1.exptech.dev/f");
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_failure_with_nothing_stored_is_passed_on_after_the_last_try() {
        let (state, hits) = server("lasttry", |n, _| {
            http("500 Internal Server Error", "", &format!("broken {n}"))
        });
        let got = tauri::async_runtime::block_on(get(&state, "/down")).unwrap();
        assert_eq!((got.status, got.body.as_slice()), (500, &b"broken 2"[..]));
        assert_eq!((got.from_cache, got.stale), (false, false));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn no_answer_at_all_is_an_error() {
        let (state, hits) = server("noanswer", |_, _| String::new());
        let error = tauri::async_runtime::block_on(get(&state, "/gone")).err();
        assert!(error.is_some_and(|e| e.starts_with("network error: ")));
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_4xx_is_an_answer_and_is_not_retried() {
        let (state, hits) = server("notfound", |_, _| http("404 Not Found", "", "none"));
        let got = tauri::async_runtime::block_on(get(&state, "/none")).unwrap();
        assert_eq!((got.status, got.body.as_slice()), (404, &b"none"[..]));
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn a_failure_with_a_stored_copy_serves_the_copy_as_stale() {
        let (state, hits) = server("staleonerror", |n, _| match n {
            0 => http("200 OK", "etag: \"v1\"\r\n", "kept"),
            _ => http("502 Bad Gateway", "", "broken"),
        });
        tauri::async_runtime::block_on(async {
            get(&state, "/stale").await.unwrap();
            until_body(&state, "GET http://test.exptech.dev/stale", b"kept").await;
            let got = get(&state, "/stale").await.unwrap();
            assert_eq!((got.status, got.body.as_slice()), (200, &b"kept"[..]));
            assert_eq!((got.from_cache, got.stale), (true, true));
        });
        assert_eq!(hits.load(Ordering::SeqCst), 4);
    }

    #[test]
    fn a_cooling_host_without_a_copy_is_refused_when_the_wait_outlasts_the_timeout() {
        let (state, hits) = server("refused", |_, _| {
            http("429 Too Many Requests", "retry-after: 30\r\n", "slow down")
        });
        tauri::async_runtime::block_on(async {
            // No time left to wait the 30 s out and ask again: the 429 itself.
            assert_eq!(get(&state, "/d").await.unwrap().status, 429);
            // While it cools, any path on the host is refused without asking.
            let error = get(&state, "/e").await.err().unwrap();
            assert!(error.starts_with("rate limited by test.exptech.dev for "));
        });
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn an_unstored_request_neither_reads_nor_writes_the_cache() {
        let (state, hits) = server("nostore", |_, req| {
            assert!(!req.to_ascii_lowercase().contains("if-none-match"));
            http(
                "200 OK",
                "etag: \"v1\"\r\ncache-control: max-age=600\r\n",
                "live",
            )
        });
        tauri::async_runtime::block_on(async {
            for _ in 0..2 {
                let mut req = to("/live");
                req.store = Some(false);
                let got = send(&state, req).await.unwrap();
                assert_eq!((got.body.as_slice(), got.from_cache), (&b"live"[..], false));
            }
            state.cache.drain();
            assert!(state
                .cache
                .get("GET http://test.exptech.dev/live")
                .is_none());
        });
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn a_429_cools_the_host_and_a_stored_copy_is_served_meanwhile() {
        let (state, hits) = server("cooldown", |n, _| match n {
            0 => http("200 OK", "etag: \"v1\"\r\n", "first"),
            _ => http("429 Too Many Requests", "retry-after: 30\r\n", "slow down"),
        });
        tauri::async_runtime::block_on(async {
            let first = get(&state, "/b").await.unwrap();
            assert_eq!(first.body.as_slice(), b"first");
            // The body is compressed and queued off this thread; wait for it.
            for _ in 0..50 {
                state.cache.drain();
                if state.cache.get("GET http://test.exptech.dev/b").is_some() {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
            // Revalidating hits the 429: the stored copy, marked stale.
            let second = get(&state, "/b").await.unwrap();
            assert_eq!(
                (second.body.as_slice(), second.stale),
                (&b"first"[..], true)
            );
            let after_429 = hits.load(Ordering::SeqCst);
            // Cooling down: served from the cache without asking.
            let third = get(&state, "/b").await.unwrap();
            assert_eq!((third.body.as_slice(), third.stale), (&b"first"[..], true));
            assert_eq!(hits.load(Ordering::SeqCst), after_429);
        });
    }

    #[test]
    fn identical_requests_in_flight_share_one_exchange() {
        let (state, hits) = server("flight", |_, _| {
            std::thread::sleep(Duration::from_millis(200));
            http("200 OK", "", "shared")
        });
        tauri::async_runtime::block_on(async {
            let (a, b, c) = tokio::join!(get(&state, "/c"), get(&state, "/c"), get(&state, "/c"));
            for r in [a, b, c] {
                assert_eq!(r.unwrap().body.as_slice(), b"shared");
            }
        });
        assert_eq!(hits.load(Ordering::SeqCst), 1);
    }

    async fn until_body(state: &ProxyState, key: &str, want: &[u8]) {
        for _ in 0..50 {
            state.cache.drain();
            if let Some(entry) = state.cache.get(key) {
                if gunzip(&entry.body_gz).as_deref() == Some(want) {
                    return;
                }
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        panic!("cache row {key} did not become {want:?}");
    }

    #[test]
    fn a_304_replays_a_decodable_body() {
        let (state, hits) = server("revalidate", |n, req| {
            if n > 0 && req.to_ascii_lowercase().contains("if-none-match") {
                http("304 Not Modified", "etag: \"v1\"\r\n", "")
            } else if n == 0 {
                http("200 OK", "etag: \"v1\"\r\n", "kept")
            } else {
                http("200 OK", "etag: \"v1\"\r\n", "should-not-download")
            }
        });
        tauri::async_runtime::block_on(async {
            let key = "GET http://test.exptech.dev/kept";
            let first = get(&state, "/kept").await.unwrap();
            assert_eq!(first.body.as_slice(), b"kept");
            until_body(&state, key, b"kept").await;
            let second = get(&state, "/kept").await.unwrap();
            assert_eq!(
                (second.body.as_slice(), second.from_cache, second.stale),
                (&b"kept"[..], true, false)
            );
        });
        assert_eq!(hits.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn an_undecodable_body_is_dropped_instead_of_304_forever() {
        let (state, hits) = server("poison304", |n, req| {
            if req.to_ascii_lowercase().contains("if-none-match") {
                http("304 Not Modified", "etag: \"v1\"\r\n", "")
            } else if n == 0 {
                http("200 OK", "etag: \"v1\"\r\n", "first")
            } else {
                http("200 OK", "etag: \"v1\"\r\n", "second")
            }
        });
        tauri::async_runtime::block_on(async {
            let key = "GET http://test.exptech.dev/poison";
            let first = get(&state, "/poison").await.unwrap();
            assert_eq!(first.body.as_slice(), b"first");
            until_body(&state, key, b"first").await;
            state.cache.poison_body(key);
            assert!(
                gunzip(&state.cache.get(key).unwrap().body_gz).is_none(),
                "poisoned body still decodes"
            );
            let second = get(&state, "/poison").await.unwrap();
            assert_eq!(
                (second.body.as_slice(), second.from_cache),
                (&b"second"[..], false)
            );
            until_body(&state, key, b"second").await;
        });
        // The 304, then one fetch with no validator. Not a stuck error.
        assert_eq!(hits.load(Ordering::SeqCst), 3);
    }

    #[test]
    fn a_fresh_undecodable_body_is_dropped_and_fetched() {
        let (state, hits) = server("poisonfresh", |n, req| {
            if req.to_ascii_lowercase().contains("if-none-match") {
                http("304 Not Modified", "etag: \"v1\"\r\n", "")
            } else if n == 0 {
                http(
                    "200 OK",
                    "etag: \"v1\"\r\ncache-control: max-age=600\r\n",
                    "stale-bytes",
                )
            } else {
                http(
                    "200 OK",
                    "etag: \"v2\"\r\ncache-control: max-age=600\r\n",
                    "fresh-bytes",
                )
            }
        });
        tauri::async_runtime::block_on(async {
            let key = "GET http://test.exptech.dev/fresh-poison";
            let first = get(&state, "/fresh-poison").await.unwrap();
            assert_eq!(first.body.as_slice(), b"stale-bytes");
            until_body(&state, key, b"stale-bytes").await;
            state.cache.poison_body(key);
            let second = get(&state, "/fresh-poison").await.unwrap();
            assert_eq!(
                (second.body.as_slice(), second.from_cache),
                (&b"fresh-bytes"[..], false)
            );
            // The poison row was dropped before the request, so no validator
            // and no 304: the first store, then this one refetch.
            assert_eq!(hits.load(Ordering::SeqCst), 2);
            until_body(&state, key, b"fresh-bytes").await;
            let third = get(&state, "/fresh-poison").await.unwrap();
            assert_eq!(
                (third.body.as_slice(), third.from_cache),
                (&b"fresh-bytes"[..], true)
            );
            assert_eq!(hits.load(Ordering::SeqCst), 2);
        });
    }
}
