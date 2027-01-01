//! The live stream: ExpTech's SSE server at api/v1/sse carries every topic the
//! app takes on one connection (sse.rs has the format). All public, so no
//! token. The server also carries trem.eew.v1, TREM's own EEW, which is not
//! this app's business and is never asked for.
//!
//! `mode=live` asks for every RTS frame, about 2 Hz; without it the server
//! sends only frames with a triggered station (it affects no other topic).
//! While the main window is hidden the stream sleeps: the map is not seen, and
//! an alert frame still arrives — which is also what brings the window back.
//! Switching is make-before-break: the new connection opens, and the old one
//! is closed once it is up; should the new one fail first, the old one carries
//! on and the handover is tried again.
//!
//! One task ([`Keeper`]) decides everything; each connection is a task of its
//! own that only reads, and reports to it.

use std::collections::HashMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};

use futures_util::StreamExt;
use serde_json::{Map, Value};
use tokio::sync::mpsc::{unbounded_channel, UnboundedReceiver, UnboundedSender};
use tokio::task::JoinHandle;

use super::sse::{self, FrameReader, Greeting, Message};
use super::types::{read_eews, Eew, Intensity};
use super::{clock, intensity_feed, level};
use crate::logging::{fmt_bytes, fmt_dur, Repeats};
use crate::{http, rt};

/// The realtime API's DNS-balanced name; the HTTP layer picks the node.
const NODE: &str = "api.lb.exptech.dev";

/// A connection is up once the server's `info` greeting arrives: the
/// subscription exists. Until then a handover keeps the connection it would
/// replace, and one that brings no greeting in this long is dropped — a hung
/// connect must not wait forever, nor hold two connections open.
const READY: Duration = Duration::from_secs(10);
/// The server comments `: ping` into every stream each 60 s. Silence for one
/// and a half of those means the connection is dead even if it looks open.
const STALE: Duration = Duration::from_secs(90);
/// Reconnect delays double from this up to [`BACKOFF_MAX`]. Kept short: the
/// stream is the early-warning path, and a node that comes back must not sit
/// unused for a minute.
const RECONNECT: Duration = Duration::from_secs(3);
const BACKOFF_MAX: Duration = Duration::from_secs(15);

/// 每條連線每隔多久在日誌寫一次統計。
const SUMMARY_EVERY: Duration = Duration::from_secs(300);
/// 心跳間隔超過這個才記警告（伺服器固定 60 秒送一次）。
const PING_GAP_WARN: Duration = Duration::from_secs(75);
/// 心跳時間戳跟本機（已對時）差超過這麼多秒才記警告。
const PING_SKEW_WARN_S: i64 = 5;

/// What the stream brings.
#[derive(Debug)]
pub enum LiveEvent {
    Rts(Map<String, Value>),
    /// Every EEW in force: replaces the previous list.
    Eew(Vec<Eew>),
    Intensity(Intensity),
    /// An eq.report.v1 message.
    Report {
        reason: i64,
        data: Value,
    },
    /// A connection came up — the first, a reconnect, or a handover. Reports
    /// are not replayed on connect: whatever was issued before it is the HTTP
    /// list's.
    Up,
}

// ─── the status lights ──────────────────────────────────────────────────────

/// The topic each status light next to the clock stands for.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Light {
    Eew,
    Rts,
}

struct Health {
    /// The connection in use has had its greeting and has not ended since.
    up: bool,
    /// Its last byte: a frame or a heartbeat.
    last: Instant,
}

struct Status {
    health: Option<Health>,
    /// Topics the connection in use does not carry, with the server's reason
    /// (refused in the greeting, or stopped by `unsubscribed`). Cleared by the
    /// next connection, which asks for every topic again.
    lost: Vec<(String, String)>,
}

static STATUS: Mutex<Status> = Mutex::new(Status {
    health: None,
    lost: Vec::new(),
});

fn with_status<R>(f: impl FnOnce(&mut Status) -> R) -> R {
    f(&mut STATUS.lock().unwrap_or_else(|e| e.into_inner()))
}

/// What is wrong with the data behind a status light — in words a user reads,
/// so never the topic's name — or `None` while it is coming: the stream
/// connected and heard from within [`STALE`], and its topic granted.
pub fn trouble(light: Light) -> Option<String> {
    with_status(|status| {
        let Some(health) = &status.health else {
            return Some("尚未連線".into());
        };
        if !health.up {
            return Some("連線中斷，重連中".into());
        }
        let quiet = health.last.elapsed();
        if quiet > STALE {
            return Some(format!("{} 沒有收到任何資料", fmt_dur(quiet)));
        }
        let topic = match light {
            Light::Eew => sse::EEW,
            Light::Rts => sse::RTS,
        };
        let (_, why) = status.lost.iter().find(|(t, _)| t == topic)?;
        let why = if why.is_empty() {
            String::new()
        } else {
            format!("（{why}）")
        };
        Some(format!("伺服器沒有傳送這項資料{why}，下次重連再要"))
    })
}

// ─── the handle ─────────────────────────────────────────────────────────────

enum Ask {
    Asleep(bool),
    /// Take a fresh connection, keeping the old one until it is up.
    Renew,
}

/// The stream, open for as long as this is held.
pub struct LiveStream {
    asks: UnboundedSender<Ask>,
    asleep: bool,
}

impl LiveStream {
    /// Opens it, asleep or awake. `on` runs on a network thread.
    pub fn open(on: impl FnMut(LiveEvent) + Send + 'static, asleep: bool) -> Self {
        Self::open_at(on, asleep, RECONNECT, |url| http::dial(&http::resolve(url)))
    }

    fn open_at(
        on: impl FnMut(LiveEvent) + Send + 'static,
        asleep: bool,
        reconnect: Duration,
        dial: fn(&str) -> String,
    ) -> Self {
        log::info!(
            "啟動即時連線：節點 {NODE}，topic {}（{}）",
            sse::TOPICS.join(","),
            if asleep {
                "休眠：rts 只收有測站觸發的資料"
            } else {
                "live"
            }
        );
        with_status(|s| s.health = None);
        let (asks, asked) = unbounded_channel();
        let (news_tx, news) = unbounded_channel();
        let keeper = Keeper {
            on: Box::new(on),
            dial,
            asleep,
            reconnect,
            failures: 0,
            dialled: 0,
            active: None,
            pending: None,
            retry: None,
            news_tx,
            repeats: Repeats::default(),
            client: http::client(None),
        };
        rt::spawn(keeper.run(asked, news));
        Self { asks, asleep }
    }

    /// Sleep (true) or wake the stream, handing over to a new connection.
    pub fn set_asleep(&mut self, asleep: bool) {
        if asleep != self.asleep {
            self.asleep = asleep;
            let _ = self.asks.send(Ask::Asleep(asleep));
        }
    }

    /// A machine that woke can leave a connection that looks open and is dead,
    /// which [`STALE`] takes a minute and a half to notice, or one still
    /// waiting out its backoff. Take a fresh connection at once.
    pub fn renew(&self) {
        let _ = self.asks.send(Ask::Renew);
    }
}

// ─── one connection ─────────────────────────────────────────────────────────

/// What a connection's task tells the keeper, with the connection's number.
enum News {
    Http {
        status: u16,
        seen: String,
    },
    /// Bytes came: the frames they completed.
    Data(Vec<Arrived>),
    Ended(String),
}

struct Arrived {
    kind: String,
    bytes: usize,
    ping: Option<String>,
    message: Option<Message>,
}

/// Reads one connection until it ends, or until its task is dropped.
async fn carry(
    client: Result<reqwest::Client, String>,
    target: String,
    number: u32,
    news: UnboundedSender<(u32, News)>,
) {
    let tell = |n| {
        let _ = news.send((number, n));
    };
    let opened = async {
        client?
            .get(&target)
            .header("Accept", "text/event-stream")
            .header("Cache-Control", "no-cache")
            .send()
            .await
            .map_err(|e| chain(&e))
    };
    let res = match opened.await {
        Ok(res) => res,
        Err(e) => {
            http::report(&target, false);
            return tell(News::Ended(e));
        }
    };
    let status = res.status();
    http::report(&target, !status.is_server_error());
    let seen = ["x-served-by", "cf-ray"]
        .iter()
        .filter_map(|name| {
            let value = res.headers().get(*name)?.to_str().ok()?;
            Some(format!("，{name}={value}"))
        })
        .collect();
    tell(News::Http {
        status: status.as_u16(),
        seen,
    });
    if !status.is_success() {
        return tell(News::Ended(format!("HTTP {}", status.as_u16())));
    }
    let mut body = res.bytes_stream();
    let mut reader = FrameReader::default();
    let why = loop {
        match body.next().await {
            None => break "stream ended".to_string(),
            Some(Err(e)) => break chain(&e),
            Some(Ok(chunk)) => tell(News::Data(
                reader.push(&chunk).into_iter().map(arrived).collect(),
            )),
        }
    };
    http::report(&target, false);
    tell(News::Ended(why));
}

fn arrived(frame: sse::Frame) -> Arrived {
    Arrived {
        kind: frame.kind().to_string(),
        bytes: frame.data.len(),
        ping: frame.comment.clone().filter(|c| c.starts_with("ping")),
        message: frame.speaks().then(|| Message::read(frame)),
    }
}

/// reqwest's own message says only that sending failed; the cause is below it.
fn chain(e: &dyn std::error::Error) -> String {
    let mut text = e.to_string();
    let mut source = e.source();
    while let Some(e) = source {
        text = format!("{text}: {e}");
        source = e.source();
    }
    text
}

/// 一條連線從撥出到結束的紀錄，照 trem-monitor（live.rs 的 ConnLog）：撥出、HTTP、
/// 問候、心跳、每 5 分鐘的統計，結束時一行總結——被交接或停止收掉的也有，所以
/// 日誌裡每條連線都有頭有尾。
///
/// Dropping it closes the connection and writes that last line.
struct Conn {
    number: u32,
    label: String,
    task: JoinHandle<()>,
    started: Instant,
    /// When its greeting came.
    ready: Option<Instant>,
    heard: Instant,
    frames: Vec<(String, u64, u64)>,
    pings: u32,
    last_ping: Option<Instant>,
    last_summary: Instant,
    /// 失敗的原因；沒有＝被我們收掉（交接、切模式、進重播）。
    outcome: Option<String>,
}

impl Conn {
    fn since(&self) -> String {
        fmt_dur(self.started.elapsed())
    }

    /// When this connection is to be given up unless it says something more.
    fn deadline(&self) -> Instant {
        let stale = self.heard + STALE;
        match self.ready {
            Some(_) => stale,
            None => stale.min(self.started + READY),
        }
    }

    /// Why it is past that.
    fn overdue(&self) -> String {
        if self.ready.is_none() {
            format!("{} 內沒有問候，放棄這條連線", fmt_dur(READY))
        } else {
            format!("{} 沒有任何資料（心跳 60s 一次），視為斷線", fmt_dur(STALE))
        }
    }

    fn count(&mut self, kind: &str, bytes: usize) {
        match self.frames.iter_mut().find(|(k, ..)| k == kind) {
            Some((_, n, total)) => {
                *n += 1;
                *total += bytes as u64;
            }
            None => self.frames.push((kind.to_string(), 1, bytes as u64)),
        }
        self.maybe_summary();
    }

    fn greeting(&self, g: Option<&Greeting>, raw: &str) {
        log::info!("{} 問候（撥出後 {}）：{raw}", self.label, self.since());
        let Some(g) = g else { return }; // 問候不是 JSON：原文已經記下
        let topics = g.topics.as_ref().map_or_else(String::new, |t| {
            format!("：收 {}/{} 個 topic", t.len(), sse::TOPICS.len())
        });
        let node = g.location.as_deref().unwrap_or("?");
        log::info!("{} 連上 {node}{topics}", self.label);
        for (topic, reason) in &g.denied {
            log::warn!(
                "{} {topic} 沒拿到：{reason}。其他 topic 照收，這個等下次重連再要",
                self.label
            );
        }
    }

    /// `: ping <unix 秒>`：記間隔，順便比對伺服器時間。
    fn ping(&mut self, text: &str) {
        if let Some(gap) = self.last_ping.map(|at| at.elapsed()) {
            if gap > PING_GAP_WARN {
                log::warn!("{} 心跳間隔 {}（正常 60s）", self.label, fmt_dur(gap));
            }
        }
        let ts = text.trim_start_matches("ping").trim().parse::<i64>();
        if let Some(ts) = ts.ok().filter(|&ts| ts > 0) {
            let skew = (clock::real_now() as f64 / 1000.0).round() as i64 - ts;
            if skew.abs() > PING_SKEW_WARN_S {
                log::warn!(
                    "{} 心跳時間戳跟本機差 {skew}s（伺服器 {ts}）：傳輸延遲或時鐘不準",
                    self.label
                );
                // Only when calibration has not been working (clock.rs).
                clock::adopt_server_time(ts * 1000, &format!(" {} 心跳", self.label));
            }
        }
        self.pings += 1;
        self.last_ping = Some(Instant::now());
        self.maybe_summary();
    }

    fn stats(&self) -> String {
        let topics: Vec<String> = self
            .frames
            .iter()
            .map(|(kind, n, bytes)| format!("{kind} {n} 筆／{}", fmt_bytes(*bytes)))
            .collect();
        let topics = if topics.is_empty() {
            "沒有資料".to_string()
        } else {
            topics.join("、")
        };
        let last = self.last_ping.map_or_else(String::new, |at| {
            format!("，最後一次 {} 前", fmt_dur(at.elapsed()))
        });
        format!("{topics}；心跳 {} 次{last}", self.pings)
    }

    fn maybe_summary(&mut self) {
        if self.last_summary.elapsed() >= SUMMARY_EVERY {
            self.last_summary = Instant::now();
            log::info!(
                "{} 統計（已連 {}）：{}",
                self.label,
                self.since(),
                self.stats()
            );
        }
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        self.task.abort();
        let level = match self.outcome {
            Some(_) => log::Level::Warn,
            None => log::Level::Info,
        };
        let why = self
            .outcome
            .as_deref()
            .unwrap_or("被收掉（交接、切換模式、進入重播或停止）");
        let (label, since) = (&self.label, self.since());
        match self.ready {
            Some(ready) => log::log!(
                level,
                "{label} 結束：{why}。歷時 {since}（連上 {}），{}",
                fmt_dur(ready.elapsed()),
                self.stats()
            ),
            None => log::log!(level, "{label} 結束（沒連上）：{why}。歷時 {since}"),
        }
    }
}

// ─── the keeper ─────────────────────────────────────────────────────────────

struct Keeper {
    on: Box<dyn FnMut(LiveEvent) + Send>,
    dial: fn(&str) -> String,
    asleep: bool,
    reconnect: Duration,
    /// Connections failed in a row.
    failures: u32,
    dialled: u32,
    /// The connection in use, and one taking over from it.
    active: Option<Conn>,
    pending: Option<Conn>,
    /// When to dial again, and whether as a handover.
    retry: Option<(Instant, bool)>,
    news_tx: UnboundedSender<(u32, News)>,
    repeats: Repeats,
    client: Result<reqwest::Client, String>,
}

impl Keeper {
    async fn run(
        mut self,
        mut asked: UnboundedReceiver<Ask>,
        mut news: UnboundedReceiver<(u32, News)>,
    ) {
        self.connect(false);
        loop {
            let deadline = [
                self.active.as_ref().map(Conn::deadline),
                self.pending.as_ref().map(Conn::deadline),
                self.retry.map(|(at, _)| at),
            ];
            let deadline = deadline.into_iter().flatten().min();
            let sleep = async {
                match deadline {
                    Some(at) => tokio::time::sleep_until(at.into()).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                // The handle was dropped: every connection closes with this.
                ask = asked.recv() => match ask {
                    None => break,
                    Some(Ask::Asleep(asleep)) => {
                        self.asleep = asleep;
                        let mode = if asleep { "休眠" } else { " live " };
                        log::info!("切成{mode}模式，建立新連線，舊的留到交接完成");
                        self.connect(true);
                    }
                    Some(Ask::Renew) => {
                        log::info!("建立新連線，舊的留到交接完成");
                        self.connect(true);
                    }
                },
                Some((number, n)) = news.recv() => self.hear(number, n),
                () = sleep => self.due(),
            }
        }
        with_status(|s| {
            if let Some(health) = &mut s.health {
                health.up = false;
            }
        });
    }

    fn url(&self) -> String {
        format!(
            "https://{NODE}/api/v1/sse?topics={}{}",
            sse::TOPICS.join(","),
            if self.asleep { "" } else { "&mode=live" }
        )
    }

    fn connect(&mut self, handover: bool) {
        self.retry = None;
        self.pending = None;
        self.dialled += 1;
        let number = self.dialled;
        let label = format!("live#{number}");
        let url = self.url();
        log::info!("{label} 撥出 {url}");
        let task = carry(
            self.client.clone(),
            (self.dial)(&url),
            number,
            self.news_tx.clone(),
        );
        let now = Instant::now();
        let conn = Conn {
            number,
            label,
            task: rt::spawn(task),
            started: now,
            ready: None,
            heard: now,
            frames: Vec::new(),
            pings: 0,
            last_ping: None,
            last_summary: now,
            outcome: None,
        };
        if handover && self.active.is_some() {
            self.pending = Some(conn);
        } else {
            self.active = Some(conn);
        }
    }

    fn conn(&mut self, number: u32) -> Option<&mut Conn> {
        [&mut self.active, &mut self.pending]
            .into_iter()
            .flatten()
            .find(|c| c.number == number)
    }

    fn is_active(&self, number: u32) -> bool {
        self.active.as_ref().is_some_and(|c| c.number == number)
    }

    /// News of a connection let go meanwhile is dropped.
    fn hear(&mut self, number: u32, news: News) {
        let Some(conn) = self.conn(number) else {
            return;
        };
        match news {
            News::Http { status, seen } => {
                log::info!(
                    "{} HTTP {status}（撥出後 {}{seen}）",
                    conn.label,
                    conn.since()
                );
                conn.heard = Instant::now();
            }
            News::Ended(why) => self.end(number, why),
            News::Data(frames) => {
                conn.heard = Instant::now();
                if self.is_active(number) {
                    with_status(|s| {
                        if let Some(health) = &mut s.health {
                            health.last = Instant::now();
                        }
                    });
                }
                for frame in frames {
                    self.frame(number, frame);
                }
            }
        }
    }

    fn frame(&mut self, number: u32, frame: Arrived) {
        let Some(conn) = self.conn(number) else {
            return;
        };
        if let Some(ping) = &frame.ping {
            conn.ping(ping);
        }
        let Some(message) = frame.message else { return };
        if conn.ready.is_none() {
            self.ready(number);
        }
        let Some(conn) = self.conn(number) else {
            return;
        };
        conn.count(&frame.kind, frame.bytes);
        self.take(number, message);
    }

    /// The connection had its greeting: it is the one in use from now on.
    fn ready(&mut self, number: u32) {
        self.failures = 0;
        if self.pending.as_ref().is_some_and(|c| c.number == number) {
            let conn = self.pending.take().expect("just seen");
            let old = self
                .active
                .as_ref()
                .map_or_else(String::new, |c| c.label.clone());
            log::info!(
                "交接完成：{} 就緒（等了 {}），關閉舊連線 {old}",
                conn.label,
                conn.since()
            );
            // Also drops a reconnect the replaced connection had asked for.
            self.retry = None;
            self.active = Some(conn);
        }
        let now = Instant::now();
        if let Some(conn) = &mut self.active {
            conn.ready = Some(now);
        }
        with_status(|s| {
            s.health = Some(Health {
                up: true,
                last: now,
            });
            // A new connection asks for every topic again.
            s.lost.clear();
        });
        (self.on)(LiveEvent::Up);
    }

    /// Hand one message on. A frame this app fails to process is the app's
    /// fault, not the connection's: dropping the connection for it would lose
    /// every frame after.
    fn take(&mut self, number: u32, message: Message) {
        let Some(conn) = self.conn(number) else {
            return;
        };
        let label = conn.label.clone();
        let event = match message {
            Message::Info(greeting, raw) => {
                conn.greeting(greeting.as_ref(), &raw);
                let Some(greeting) = greeting else { return };
                let Some(topics) = greeting.topics else {
                    return;
                };
                let denied: HashMap<_, _> = greeting.denied.into_iter().collect();
                with_status(|s| {
                    s.lost = sse::TOPICS
                        .iter()
                        .filter(|t| !topics.iter().any(|got| got == *t))
                        .map(|t| {
                            let why = denied.get(*t).cloned().unwrap_or_default();
                            (t.to_string(), why)
                        })
                        .collect();
                });
                return;
            }
            Message::Unsubscribed(topic, reason) => {
                log::warn!(
                    "{label} {} 被伺服器停掉：{reason}。其他 topic 照收，等下次重連再要",
                    topic.as_deref().unwrap_or("topic")
                );
                if let Some(topic) = topic {
                    with_status(|s| {
                        s.lost.retain(|(t, _)| *t != topic);
                        s.lost.push((topic, reason));
                    });
                }
                return;
            }
            Message::Close(reason) => {
                log::warn!("{label} 伺服器主動關閉：{reason}，立即重連");
                return self.end(number, "伺服器主動關閉".into());
            }
            Message::Unknown(event) => {
                log::info!("{label} 略過 app 不認得的 event {event}");
                return;
            }
            Message::Bad(event, e) => {
                if let Some(again) = self.repeats.again(&format!("{event}|{e}")) {
                    log::error!("{label} 處理 {event} 時出錯，連線保留{again}：{e}");
                }
                return;
            }
            Message::Rts(payload) => LiveEvent::Rts(payload),
            Message::Intensity(xml) => {
                let Some(report) = intensity_feed::read_xml(&xml) else {
                    log::warn!("{label} {} 解不開，略過", sse::INTENSITY);
                    return;
                };
                log::info!(
                    "{label} 收到 {}：EventID={} 第 {} 報 {} 最大震度 {}",
                    sse::INTENSITY,
                    report.id,
                    report.serial,
                    report.status,
                    level::label(report.max.into())
                );
                LiveEvent::Intensity(report)
            }
            Message::Eew(list) => {
                let list = read_eews(&list);
                log::info!("{label} 收到 EEW：{}", summary(&list));
                LiveEvent::Eew(list)
            }
            Message::Report { reason, data } => {
                log::info!(
                    "{label} 收到 {}：reason {reason} {}｜{} M{}",
                    sse::REPORT,
                    data["id"].as_str().unwrap_or("?"),
                    data["loc"].as_str().unwrap_or("?"),
                    data["mag"]
                );
                LiveEvent::Report { reason, data }
            }
        };
        (self.on)(event);
    }

    /// A connection ended by itself: another is opened in its place.
    fn end(&mut self, number: u32, why: String) {
        if self.is_active(number) {
            let mut conn = self.active.take().expect("just seen");
            conn.outcome = Some(why);
            drop(conn);
            with_status(|s| {
                if let Some(health) = &mut s.health {
                    health.up = false;
                }
            });
            // One taking over already is that other, unless it fails too.
            self.retry_soon(false);
        } else if let Some(mut conn) = self.pending.take_if(|c| c.number == number) {
            conn.outcome = Some(why);
            log::warn!(
                "交接失敗：新連線 {} 在就緒前就結束，保留目前的連線 {}",
                conn.label,
                self.active.as_ref().map_or("（無）", |c| c.label.as_str())
            );
            drop(conn);
            self.retry_soon(true);
        }
    }

    fn retry_soon(&mut self, handover: bool) {
        let delay = self
            .reconnect
            .saturating_mul(1 << self.failures.min(8))
            .min(BACKOFF_MAX);
        self.failures += 1;
        log::info!(
            "live {} 後{}（連續失敗 {} 次）",
            fmt_dur(delay),
            if handover { "再試交接" } else { "重連" },
            self.failures
        );
        self.retry = Some((Instant::now() + delay, handover));
    }

    /// Whatever [`Keeper::run`] slept until.
    fn due(&mut self) {
        let now = Instant::now();
        let overdue: Vec<(u32, String)> = [&self.active, &self.pending]
            .into_iter()
            .flatten()
            .filter(|c| c.deadline() <= now)
            .map(|c| (c.number, c.overdue()))
            .collect();
        for (number, why) in overdue {
            self.end(number, why);
        }
        if let Some((_, handover)) = self.retry.take_if(|(at, _)| *at <= now) {
            self.connect(handover);
        }
    }
}

/// 一個 EEW 訊框的內容，一則一段：編號、第幾報、單位、預警或警報、規模與震央。
fn summary(list: &[Eew]) -> String {
    if list.is_empty() {
        return "空的（目前沒有生效中的預警）".into();
    }
    let one = |e: &Eew| {
        let kind = if e.alert() {
            "警報"
        } else if e.cancelled() {
            "取消"
        } else {
            "預警"
        };
        let lag = if e.time > 1_000_000_000_000 {
            let ms = (clock::real_now() - e.time).max(0) as u64;
            format!("，發布後 {} 收到", fmt_dur(Duration::from_millis(ms)))
        } else {
            String::new()
        };
        format!(
            "{} {} 第 {} 報 {kind} M{} {} 最大 {}{lag}",
            e.author,
            e.id,
            e.serial,
            e.eq.mag,
            e.eq.loc,
            level::label(e.eq.max)
        )
    };
    list.iter().map(one).collect::<Vec<_>>().join("；")
}

#[cfg(test)]
mod tests {
    //! The live connection end to end against a local SSE server: the URL it
    //! asks for, each topic reaching its handler, the status lights, `close`
    //! and reconnect, and the sleep/live handover.

    use super::super::sse::fixtures;
    use super::*;
    use serde_json::json;
    use std::io::{BufRead, BufReader, Read, Write};
    use std::net::{TcpListener, TcpStream};
    use std::sync::{Arc, OnceLock};

    struct Peer {
        path: String,
        socket: TcpStream,
        closed: Arc<Mutex<bool>>,
    }

    impl Peer {
        fn push(&self, text: &str) {
            let _ = (&self.socket).write_all(text.as_bytes());
        }
        fn end(&self) {
            let _ = self.socket.shutdown(std::net::Shutdown::Write);
        }
        fn closed(&self) -> bool {
            *self.closed.lock().unwrap()
        }
    }

    static PORT: OnceLock<u16> = OnceLock::new();
    type Peers = Arc<Mutex<Vec<Peer>>>;

    fn serve() -> Peers {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        PORT.set(listener.local_addr().unwrap().port()).unwrap();
        let peers: Peers = Arc::default();
        let accepted = peers.clone();
        std::thread::spawn(move || {
            for socket in listener.incoming().flatten() {
                let mut lines = BufReader::new(socket.try_clone().unwrap()).lines();
                let first = lines.next().unwrap().unwrap();
                while lines.next().is_some_and(|l| l.is_ok_and(|l| !l.is_empty())) {}
                (&socket)
                    .write_all(b"HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n")
                    .unwrap();
                let closed = Arc::new(Mutex::new(false));
                let (gone, mut rest) = (closed.clone(), socket.try_clone().unwrap());
                std::thread::spawn(move || {
                    // The client sends nothing more: this returns once it hangs up.
                    let _ = rest.read(&mut [0; 16]);
                    *gone.lock().unwrap() = true;
                });
                accepted.lock().unwrap().push(Peer {
                    path: first.split(' ').nth(1).unwrap().to_string(),
                    socket,
                    closed,
                });
            }
        });
        peers
    }

    fn wait(what: &str, mut ok: impl FnMut() -> bool) {
        let until = Instant::now() + Duration::from_secs(5);
        while !ok() {
            assert!(Instant::now() < until, "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(3));
        }
    }

    #[test]
    fn the_connection_from_first_to_last() {
        const LIVE: &str =
            "/api/v1/sse?topics=trem.intensity.v1,eq.eew.v1,eq.report.v1,trem.rts.v1&mode=live";
        const ASLEEP: &str =
            "/api/v1/sse?topics=trem.intensity.v1,eq.eew.v1,eq.report.v1,trem.rts.v1";
        let greeting = fixtures::block("info", &fixtures::greeting().to_string());

        let peers = serve();
        let got: Arc<Mutex<Vec<LiveEvent>>> = Arc::default();
        let sink = got.clone();
        let mut stream = LiveStream::open_at(
            move |event| sink.lock().unwrap().push(event),
            false,
            Duration::from_millis(60),
            |url| {
                let path = url.strip_prefix("https://api.lb.exptech.dev").unwrap();
                format!("http://127.0.0.1:{}{path}", PORT.get().unwrap())
            },
        );
        let count = || peers.lock().unwrap().len();
        let push = |n: usize, text: &str| peers.lock().unwrap()[n].push(text);
        let closed = |n: usize| peers.lock().unwrap()[n].closed();
        let path = |n: usize| peers.lock().unwrap()[n].path.clone();
        let ups = || {
            let got = got.lock().unwrap();
            got.iter().filter(|e| matches!(e, LiveEvent::Up)).count()
        };

        // One connection, every topic, mode=live while awake.
        wait("the first connection", || count() == 1);
        assert_eq!(path(0), LIVE);
        assert_eq!(trouble(Light::Eew).as_deref(), Some("尚未連線"));
        push(0, &format!("retry: 3000\n\n{greeting}"));
        wait("the greeting", || ups() == 1);
        assert_eq!((trouble(Light::Eew), trouble(Light::Rts)), (None, None));

        // Each topic reaches its handler, decoded.
        let report = json!({"reason": 0, "data": fixtures::report()});
        for (topic, data) in [
            (sse::EEW, fixtures::packed(fixtures::eews())),
            (sse::REPORT, fixtures::packed(report)),
            (sse::RTS, fixtures::packed(fixtures::rts())),
            (sse::INTENSITY, fixtures::packed(fixtures::XML)),
        ] {
            push(0, &fixtures::block(topic, &data));
        }
        push(0, ": ping 1790000000\n\n");
        wait("every topic", || got.lock().unwrap().len() == 5);
        {
            let got = got.lock().unwrap();
            assert!(matches!(&got[1], LiveEvent::Eew(l) if l[0].id == "1150001"));
            assert!(
                matches!(&got[2], LiveEvent::Report { reason: 0, data } if *data == fixtures::report())
            );
            assert!(matches!(&got[3], LiveEvent::Rts(p) if p["stations"].is_object()));
            assert!(matches!(&got[4], LiveEvent::Intensity(i) if i.max == 2));
        }

        // A topic the server stops turns its light red, in words that do not name it.
        let stopped = json!({"topic": sse::RTS, "reason": "quota exceeded"});
        push(0, &fixtures::block("unsubscribed", &stopped.to_string()));
        wait("the rts light", || trouble(Light::Rts).is_some());
        let why = trouble(Light::Rts).unwrap();
        assert!(why.contains("quota exceeded") && !why.contains("trem."));
        assert_eq!(trouble(Light::Eew), None);

        // `close`: reconnect, and a new connection asks for every topic again.
        push(0, &fixtures::block("close", "server restarting"));
        wait("the reconnect", || count() == 2);
        wait("the first connection closed", || closed(0));
        assert_eq!(path(1), LIVE);
        let denied = json!({"topics": [sse::INTENSITY, sse::REPORT, sse::RTS], "denied": {sse::EEW: "quota exceeded"}});
        push(1, &fixtures::block("info", &denied.to_string()));
        wait("the second greeting", || ups() == 2);
        wait("the eew light", || trouble(Light::Eew).is_some());
        assert_eq!(trouble(Light::Rts), None);

        // Going to sleep hands over to a connection without mode=live; the
        // old one stays until the new one is up.
        stream.set_asleep(true);
        wait("the handover connection", || count() == 3);
        assert_eq!(path(2), ASLEEP);
        assert!(!closed(1));
        push(2, &greeting);
        wait("the old connection closed", || closed(1));
        assert_eq!(ups(), 3);
        assert_eq!(trouble(Light::Eew), None);

        // A handover that ends before its greeting keeps the connection in
        // use, and is tried again.
        stream.set_asleep(false);
        wait("the handover connection", || count() == 4);
        peers.lock().unwrap()[3].end();
        wait("the second try", || count() == 5);
        assert_eq!((path(3).as_str(), path(4).as_str()), (LIVE, LIVE));
        assert!(!closed(2) && trouble(Light::Eew).is_none());
        assert_eq!(ups(), 3);
        push(4, &greeting);
        wait("the old connection closed", || closed(2));
        assert_eq!(ups(), 4);

        // The old connection ending during a handover does not open a third.
        stream.set_asleep(true);
        wait("the handover connection", || count() == 6);
        peers.lock().unwrap()[4].end();
        wait("the light to go red", || trouble(Light::Eew).is_some());
        push(5, &greeting);
        wait("the greeting", || ups() == 5);
        assert_eq!(trouble(Light::Eew), None);
        std::thread::sleep(Duration::from_millis(150)); // past the reconnect the old one asked for
        assert_eq!(count(), 6);

        // Another switch drops the handover under way.
        stream.set_asleep(false);
        wait("the first handover", || count() == 7);
        stream.set_asleep(true);
        wait("the second handover", || count() == 8);
        wait("the first one dropped", || closed(6));
        assert!(!closed(5));
        push(7, &greeting);
        wait("the old connection closed", || closed(5));
        assert_eq!((ups(), count()), (6, 8));

        // Stopping closes it and nothing reconnects.
        drop(stream);
        wait("the connection closed", || closed(7));
        std::thread::sleep(Duration::from_millis(150));
        assert_eq!(count(), 8);
        assert!(trouble(Light::Eew).is_some());
    }
}
