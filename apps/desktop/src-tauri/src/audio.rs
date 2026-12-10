//! All sound-effect playback lives in Rust (rodio), never in the WebView.
//!
//! Why: when the WebView (WebView2 / WKWebView) plays audio, OBS window capture
//! grabs it abnormally. Routing every clip through this native engine keeps the
//! audio bound to the app process instead of the WebView.
//!
//! This faithfully ports the behavior of the old `src/js/index/core/audio.js`:
//!   * 4 independent serial queues: `eew`, `pga`, `shindo`, `update`.
//!     Each queue plays one clip at a time (FIFO); different queues overlap.
//!   * In-queue priority preemption removes *pending* lower-priority clips.
//!   * Some clips bypass the queues and play immediately (may overlap):
//!     REPORT, INTENSITY, TSUNAMI.
//!   * `ALERT` is enqueued twice (double-play).
//!   * Per-clip volume: SHINDO0 = 0.4, UPDATE = 0.2, everything else = 1.0.
//!
//! The output follows the system default device. A stream stays on the device
//! it opened, so when cpal reports that the default changed or went away, the
//! audio thread drops the stream and its players and opens the default again.
//! Clips the switch cut off start over on the new output; clips still waiting
//! in a queue are kept.

use std::collections::{HashMap, VecDeque};
use std::error::Error as _;
use std::io::Cursor;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use rodio::mixer::Mixer;
use rodio::{
    CpalError, CpalErrorKind, Decoder, DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink, Player,
};

/// The 11 bundled clips, embedded straight into the binary (~245 KB total).
fn sound_bytes(name: &str) -> Option<&'static [u8]> {
    let bytes: &'static [u8] = match name {
        "ALERT" => include_bytes!("../../../../packages/core/static/audio/ALERT.mp3"),
        "EEW" => include_bytes!("../../../../packages/core/static/audio/EEW.mp3"),
        "UPDATE" => include_bytes!("../../../../packages/core/static/audio/UPDATE.mp3"),
        "PGA1" => include_bytes!("../../../../packages/core/static/audio/PGA1.mp3"),
        "PGA2" => include_bytes!("../../../../packages/core/static/audio/PGA2.mp3"),
        "SHINDO0" => include_bytes!("../../../../packages/core/static/audio/SHINDO0.mp3"),
        "SHINDO1" => include_bytes!("../../../../packages/core/static/audio/SHINDO1.mp3"),
        "SHINDO2" => include_bytes!("../../../../packages/core/static/audio/SHINDO2.mp3"),
        "INTENSITY" => include_bytes!("../../../../packages/core/static/audio/INTENSITY.mp3"),
        "REPORT" => include_bytes!("../../../../packages/core/static/audio/REPORT.mp3"),
        "TSUNAMI" => include_bytes!("../../../../packages/core/static/audio/TSUNAMI.mp3"),
        _ => return None,
    };
    Some(bytes)
}

/// Per-clip volume (mirrors constant.js overrides).
fn volume_for(name: &str) -> f32 {
    match name {
        "SHINDO0" => 0.4,
        "UPDATE" => 0.2,
        _ => 1.0,
    }
}

/// Which pending clips a newly enqueued clip evicts from its queue.
/// Mirrors `priorityRules` in audio.js:104-116.
fn preempts(sound: &str) -> &'static [&'static str] {
    match sound {
        "PGA2" => &["PGA1", "PGA0"],
        "PGA1" => &["PGA0"],
        "SHINDO2" => &["SHINDO1", "SHINDO0"],
        "SHINDO1" => &["SHINDO0"],
        "ALERT" => &["EEW"],
        _ => &[],
    }
}

const QUEUES: [&str; 4] = ["eew", "pga", "shindo", "update"];

/// How often a queue with a clip waiting checks whether the one ahead of it
/// has finished.
const PUMP: Duration = Duration::from_millis(30);

/// Commands that arrive within this long of each other are handled together,
/// up to [`BATCH_MAX`] after the first. See `run_audio_thread`.
const BATCH_QUIET: Duration = Duration::from_millis(10);
const BATCH_MAX: Duration = Duration::from_millis(30);

/// After losing the output, the next open waits until this long after the
/// last one, so a stream that fails as soon as it opens cannot spin the thread.
const REOPEN_GAP: Duration = Duration::from_millis(500);

/// After an open fails, clips asked for within this long do not try again.
const RETRY_GAP: Duration = Duration::from_secs(1);

enum AudioCommand {
    /// Add a clip to a named serial queue (with priority preemption).
    Enqueue { queue: String, sound: String },
    /// Play a clip immediately, bypassing the queues (may overlap).
    PlayDirect { sound: String },
    /// Drop all *pending* clips in a queue (does not stop the current clip).
    Clear { queue: String },
    /// Stop everything and empty every queue.
    StopAll,
    /// Play a clip on the preview player, cutting off the preview before it —
    /// the settings page's 試聽. Never touches the queues, so an alert
    /// playing meanwhile carries on.
    Preview { sound: String },
    /// The stream opened as `generation` no longer plays to the system
    /// default: its device went away, or the default moved elsewhere. Sent
    /// by that stream's error callback.
    OutputLost { generation: u64, error: String },
}

/// Handle held in Tauri state; forwards commands to the dedicated audio thread.
#[derive(Clone)]
pub struct AudioEngine {
    tx: Arc<Sender<AudioCommand>>,
}

impl AudioEngine {
    /// Spawns the audio thread that owns the output stream and its players.
    /// rodio's stream is not `Send`, so it lives entirely on this thread and we
    /// talk to it over an mpsc channel.
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<AudioCommand>();
        let tx = Arc::new(tx);
        // The stream's error callback reports through a weak handle, so it
        // does not hold the channel open: dropping the engine still ends the
        // thread.
        let lost = Arc::downgrade(&tx);
        thread::Builder::new()
            .name("trem-audio".into())
            .spawn(move || run_audio_thread(rx, lost))
            .expect("failed to spawn audio thread");
        AudioEngine { tx }
    }

    pub fn enqueue(&self, queue: &str, sound: &str) {
        let _ = self.tx.send(AudioCommand::Enqueue {
            queue: queue.to_string(),
            sound: sound.to_string(),
        });
    }

    pub fn play_direct(&self, sound: &str) {
        let _ = self.tx.send(AudioCommand::PlayDirect {
            sound: sound.to_string(),
        });
    }

    pub fn clear(&self, queue: &str) {
        let _ = self.tx.send(AudioCommand::Clear {
            queue: queue.to_string(),
        });
    }

    pub fn stop_all(&self) {
        let _ = self.tx.send(AudioCommand::StopAll);
    }

    pub fn preview(&self, sound: &str) {
        let _ = self.tx.send(AudioCommand::Preview {
            sound: sound.to_string(),
        });
    }
}

fn run_audio_thread(rx: Receiver<AudioCommand>, lost: Weak<Sender<AudioCommand>>) {
    let mut engine = Engine::new(lost);
    engine.open();

    loop {
        // Wait for the next command, waking early only when a queued clip
        // waits on the one ahead of it or a lost output is due to reopen.
        // Otherwise wait indefinitely: this thread used to wake every 30 ms
        // for the life of the app, clip or no clip.
        let first = match engine.next_wake() {
            Some(at) => match rx.recv_timeout(at.saturating_duration_since(Instant::now())) {
                Ok(cmd) => Some(cmd),
                Err(mpsc::RecvTimeoutError::Timeout) => None,
                Err(mpsc::RecvTimeoutError::Disconnected) => return,
            },
            None => match rx.recv() {
                Ok(cmd) => Some(cmd),
                Err(_) => return,
            },
        };

        if let Some(cmd) = first {
            engine.handle(cmd);
            // Commands sent together are handled together, so a later one can
            // still evict an earlier one before it starts — RtsShindo2 dropping
            // RtsShindo1 from the same RTS frame. The 30 ms poll this replaces
            // did that by accident, for commands inside one tick; this gathers
            // until the channel has been quiet for BATCH_QUIET, never past the
            // old poll's worst case.
            let until = Instant::now() + BATCH_MAX;
            loop {
                let left = until.saturating_duration_since(Instant::now());
                match rx.recv_timeout(BATCH_QUIET.min(left)) {
                    Ok(cmd) => engine.handle(cmd),
                    Err(mpsc::RecvTimeoutError::Timeout) => break,
                    Err(mpsc::RecvTimeoutError::Disconnected) => return,
                }
            }
        }

        engine.reopen_if_due();
        engine.pump();
    }
}

/// Everything the audio thread owns. The output comes and goes with the
/// device; the clips waiting in the queues outlive it.
struct Engine {
    output: Option<Output>,
    /// Clips waiting in each queue for the one ahead of them to finish.
    pending: HashMap<&'static str, VecDeque<String>>,
    /// Direct clips the last lost output cut off, to start on the next one.
    pending_direct: Vec<String>,
    /// Counts opens, so an error from a stream already replaced is ignored.
    generation: u64,
    /// When the output was last opened, or an open last tried.
    last_open: Option<Instant>,
    /// When to open the output again after losing it.
    reopen_at: Option<Instant>,
    lost: Weak<Sender<AudioCommand>>,
}

/// An open stream on the system default output and the players on its mixer.
/// Dropping it stops everything playing and closes the stream.
struct Output {
    queues: HashMap<&'static str, QueuePlayer>,
    /// Clips playing outside the queues, until they finish.
    direct: Vec<Playing>,
    preview: Option<Player>,
    mixer: Mixer,
    /// Declared last so the players above stop before the stream closes.
    /// `None` only in tests, where nothing drains the mixer.
    _stream: Option<MixerDeviceSink>,
}

struct QueuePlayer {
    player: Player,
    /// The clip last started on `player`, still playing while it is not empty.
    sound: Option<String>,
}

struct Playing {
    sound: String,
    player: Player,
}

impl Engine {
    fn new(lost: Weak<Sender<AudioCommand>>) -> Self {
        Engine {
            output: None,
            pending: QUEUES.iter().map(|&q| (q, VecDeque::new())).collect(),
            pending_direct: Vec::new(),
            generation: 0,
            last_open: None,
            reopen_at: None,
            lost,
        }
    }

    /// Opens a stream on the system default output. If that fails, every clip
    /// waiting is dropped: played whenever a device turns up, an alert could
    /// be minutes late.
    fn open(&mut self) -> bool {
        self.generation += 1;
        self.last_open = Some(Instant::now());
        self.reopen_at = None;
        match open_default_output(self.generation, self.lost.clone()) {
            Ok(stream) => {
                let config = stream.config();
                log::info!(
                    "音效輸出：系統預設裝置（{} Hz、{} 聲道）",
                    config.sample_rate(),
                    config.channel_count()
                );
                let mixer = stream.mixer().clone();
                self.output = Some(Output::new(mixer, Some(stream)));
                true
            }
            Err(e) => {
                log::error!("開不了系統預設的音訊輸出，下次要播音效時再試：{e}");
                let dropped = self.pending.values().map(VecDeque::len).sum::<usize>()
                    + self.pending_direct.len();
                if dropped > 0 {
                    log::warn!("沒有音訊輸出，{dropped} 個等待中的音效不播");
                }
                self.pending.values_mut().for_each(VecDeque::clear);
                self.pending_direct.clear();
                false
            }
        }
    }

    /// Whether a clip asked for now can play: there is an output, one is due
    /// to reopen shortly, or opening one now works.
    fn ready(&mut self) -> bool {
        if self.output.is_some() || self.reopen_at.is_some() {
            return true;
        }
        if self.last_open.is_some_and(|at| at.elapsed() < RETRY_GAP) {
            return false;
        }
        self.open()
    }

    /// The stream opened as `generation` is lost: drop it, keep the clips it
    /// cut off, and open the default again — at once, unless the last open
    /// was under REOPEN_GAP ago.
    fn lose(&mut self, generation: u64, error: &str) {
        if generation != self.generation {
            log::debug!("已經換掉的音效輸出回報錯誤，略過：{error}");
            return;
        }
        let Some(output) = self.output.take() else {
            return;
        };
        let Output {
            queues,
            direct,
            preview,
            mixer,
            _stream,
        } = output;
        let mut cut = 0;
        for (queue, qp) in queues {
            if let (false, Some(sound)) = (qp.player.empty(), qp.sound) {
                if let Some(pending) = self.pending.get_mut(queue) {
                    // Back in the queue it would be pending, so a clip waiting
                    // behind it that preempts it wins, as on enqueue.
                    let outranked = pending
                        .iter()
                        .any(|p| preempts(p).contains(&sound.as_str()));
                    if !outranked {
                        pending.push_front(sound);
                        cut += 1;
                    }
                }
            }
        }
        for clip in direct {
            if !clip.player.empty() {
                self.pending_direct.push(clip.sound);
                cut += 1;
            }
        }
        drop((preview, mixer, _stream));

        let now = Instant::now();
        self.reopen_at = Some(self.last_open.map_or(now, |at| (at + REOPEN_GAP).max(now)));
        if cut > 0 {
            log::warn!(
                "音效輸出中斷（{error}），改用系統現在的預設輸出，{cut} 個播到一半的音效重播"
            );
        } else {
            log::warn!("音效輸出中斷（{error}），改用系統現在的預設輸出");
        }
    }

    fn reopen_if_due(&mut self) {
        if self.reopen_at.is_some_and(|at| Instant::now() >= at) {
            self.open();
        }
    }

    /// When the thread must wake without a command: a queued clip waits on
    /// the one ahead of it, or a lost output is due to reopen.
    fn next_wake(&self) -> Option<Instant> {
        let waiting = self.output.is_some() && self.pending.values().any(|q| !q.is_empty());
        let pump = waiting.then(|| Instant::now() + PUMP);
        match (pump, self.reopen_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Advances each queue: if its player finished, start the next clip. Then
    /// start the direct clips a lost output cut off.
    fn pump(&mut self) {
        let Some(out) = self.output.as_mut() else {
            return;
        };
        for (&queue, qp) in out.queues.iter_mut() {
            if qp.player.empty() {
                qp.sound = None;
                if let Some(sound) = self.pending.get_mut(queue).and_then(VecDeque::pop_front) {
                    play_clip(&qp.player, &sound, queue);
                    qp.sound = Some(sound);
                }
            }
        }
        for sound in self.pending_direct.drain(..) {
            out.play_direct(sound);
        }
    }

    fn handle(&mut self, cmd: AudioCommand) {
        match cmd {
            AudioCommand::Enqueue { queue, sound } => {
                if !self.pending.contains_key(queue.as_str()) {
                    log::warn!("沒有 {queue} 這個佇列，{sound} 不播");
                    return;
                }
                if !self.ready() {
                    log::warn!("沒有音訊輸出，{sound} 不播（{queue}）");
                    return;
                }
                let Some(pending) = self.pending.get_mut(queue.as_str()) else {
                    return;
                };
                // Evict pending lower-priority clips this clip preempts.
                let evict = preempts(&sound);
                if !evict.is_empty() {
                    let before = pending.len();
                    pending.retain(|p| !evict.contains(&p.as_str()));
                    if pending.len() < before {
                        log::debug!(
                            "{queue} 佇列：{sound} 取代了 {} 個還沒播的較低優先音效",
                            before - pending.len()
                        );
                    }
                }
                // ALERT double-plays (audio.js:44-47).
                if sound == "ALERT" {
                    pending.push_back(sound.clone());
                }
                pending.push_back(sound);
            }
            AudioCommand::PlayDirect { sound } => {
                if !self.ready() {
                    log::warn!("沒有音訊輸出，{sound} 不播（直接播放）");
                    return;
                }
                match self.output.as_mut() {
                    Some(out) => out.play_direct(sound),
                    // An output is due to reopen; pump() starts it there.
                    None => self.pending_direct.push(sound),
                }
            }
            AudioCommand::Clear { queue } => {
                if let Some(pending) = self.pending.get_mut(queue.as_str()) {
                    pending.clear();
                }
            }
            AudioCommand::StopAll => {
                let waiting = self.pending.values().map(VecDeque::len).sum::<usize>()
                    + self.pending_direct.len();
                log::info!("停止所有音效：播放中的停掉，排隊中的 {waiting} 個清掉");
                self.pending.values_mut().for_each(VecDeque::clear);
                self.pending_direct.clear();
                if let Some(out) = self.output.as_mut() {
                    out.stop_all();
                }
            }
            AudioCommand::Preview { sound } => {
                if !self.ready() {
                    log::warn!("沒有音訊輸出，試聽 {sound} 不播");
                    return;
                }
                match self.output.as_mut() {
                    Some(out) => {
                        let player = Player::connect_new(&out.mixer);
                        play_clip(&player, &sound, "試聽");
                        // Replacing the previous preview drops it, which stops it.
                        out.preview = Some(player);
                    }
                    None => log::warn!("音效輸出正在重新開啟，試聽 {sound} 略過"),
                }
            }
            AudioCommand::OutputLost { generation, error } => self.lose(generation, &error),
        }
    }
}

impl Output {
    fn new(mixer: Mixer, stream: Option<MixerDeviceSink>) -> Self {
        let queues = QUEUES
            .iter()
            .map(|&q| {
                let player = Player::connect_new(&mixer);
                (
                    q,
                    QueuePlayer {
                        player,
                        sound: None,
                    },
                )
            })
            .collect();
        Output {
            queues,
            direct: Vec::new(),
            preview: None,
            mixer,
            _stream: stream,
        }
    }

    /// Plays a clip on a player of its own, so it may overlap anything else.
    fn play_direct(&mut self, sound: String) {
        self.direct.retain(|clip| !clip.player.empty());
        let player = Player::connect_new(&self.mixer);
        play_clip(&player, &sound, "直接播放");
        self.direct.push(Playing { sound, player });
    }

    /// Stops everything playing. Each queue's player is replaced rather than
    /// stopped: a stopped player counts as busy until the mixer drains it, so
    /// the next clip waited for that, and on a stream that has stopped
    /// draining the queue never played again.
    fn stop_all(&mut self) {
        for qp in self.queues.values_mut() {
            qp.player = Player::connect_new(&self.mixer);
            qp.sound = None;
        }
        self.direct.clear();
        self.preview = None;
    }
}

/// Opens a stream on the system default output. Its error callback sends
/// [`AudioCommand::OutputLost`] when the stream stops reaching the default:
/// cpal's default-device stream on Windows reports a new default as
/// `StreamInvalidated` and none at all as `DeviceNotAvailable`.
fn open_default_output(
    generation: u64,
    lost: Weak<Sender<AudioCommand>>,
) -> Result<MixerDeviceSink, String> {
    let on_error = move |err: CpalError| match err.kind() {
        // The stream followed the new default by itself (CoreAudio).
        CpalErrorKind::DeviceChanged => log::info!("系統預設輸出換了，音效已經跟過去"),
        // A glitch or a priority hint; the stream plays on.
        CpalErrorKind::Xrun | CpalErrorKind::RealtimeDenied => {}
        _ => {
            if let Some(tx) = lost.upgrade() {
                let _ = tx.send(AudioCommand::OutputLost {
                    generation,
                    error: err.to_string(),
                });
            }
        }
    };
    let mut stream = DeviceSinkBuilder::from_default_device()
        .and_then(|builder| {
            builder
                .with_error_callback(on_error)
                .open_sink_or_fallback()
        })
        .map_err(|e| describe(&e))?;
    // It is dropped on purpose whenever the device changes.
    stream.log_on_drop(false);
    Ok(stream)
}

/// rodio's message plus the cpal error under it, which says what went wrong.
fn describe(e: &DeviceSinkError) -> String {
    match e.source() {
        Some(cause) => format!("{e}：{cause}"),
        None => e.to_string(),
    }
}

fn decode(sound: &str) -> Option<Decoder<Cursor<&'static [u8]>>> {
    let bytes = sound_bytes(sound)?;
    Decoder::new(Cursor::new(bytes)).ok()
}

/// Decode `sound` and start it on `player` at its per-clip volume (no-op if
/// unknown). `from` is the queue, or how it was asked for, for the log.
fn play_clip(player: &Player, sound: &str, from: &str) {
    match decode(sound) {
        Some(source) => {
            let volume = volume_for(sound);
            log::info!("開始播放 {sound}（{from}，音量 {volume}）");
            player.set_volume(volume);
            player.append(source);
            player.play();
        }
        None => log::warn!("{sound} 不是內建的音效或解不開，略過（{from}）"),
    }
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn audio_enqueue(engine: tauri::State<'_, AudioEngine>, queue: String, sound: String) {
    engine.enqueue(&queue, &sound);
}

#[tauri::command]
pub fn audio_play(engine: tauri::State<'_, AudioEngine>, sound: String) {
    engine.play_direct(&sound);
}

#[tauri::command]
pub fn audio_clear(engine: tauri::State<'_, AudioEngine>, queue: String) {
    engine.clear(&queue);
}

#[tauri::command]
pub fn audio_stop_all(engine: tauri::State<'_, AudioEngine>) {
    engine.stop_all();
}

#[tauri::command]
pub fn audio_preview(engine: tauri::State<'_, AudioEngine>, sound: String) {
    engine.preview(&sound);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn alert_preempts_eew_and_double_plays() {
        // Exercises the queue's preemption + double-play logic on the pending
        // VecDeque directly (no real sink needed).
        let mut pending: VecDeque<String> = VecDeque::new();
        pending.push_back("EEW".into());

        // Simulate ALERT enqueue.
        let evict = preempts("ALERT");
        pending.retain(|p| !evict.contains(&p.as_str()));
        pending.push_back("ALERT".into());
        pending.push_back("ALERT".into());

        assert_eq!(
            pending,
            VecDeque::from(vec!["ALERT".to_string(), "ALERT".to_string()])
        );
    }

    #[test]
    fn pga2_evicts_pending_pga1() {
        let mut pending: VecDeque<String> = VecDeque::from(vec!["PGA1".to_string()]);
        let evict = preempts("PGA2");
        pending.retain(|p| !evict.contains(&p.as_str()));
        pending.push_back("PGA2".into());
        assert_eq!(pending, VecDeque::from(vec!["PGA2".to_string()]));
    }

    #[test]
    fn volumes_match_source() {
        assert_eq!(volume_for("SHINDO0"), 0.4);
        assert_eq!(volume_for("UPDATE"), 0.2);
        assert_eq!(volume_for("ALERT"), 1.0);
    }

    #[test]
    fn every_sound_decodes() {
        for name in [
            "ALERT",
            "EEW",
            "UPDATE",
            "PGA1",
            "PGA2",
            "SHINDO0",
            "SHINDO1",
            "SHINDO2",
            "INTENSITY",
            "REPORT",
            "TSUNAMI",
        ] {
            assert!(decode(name).is_some(), "failed to decode {name}");
        }
    }

    /// An engine whose output is a mixer nothing drains — a stream whose
    /// device has gone. No real device is opened.
    fn dead_engine() -> (Engine, rodio::mixer::MixerSource) {
        let (mixer, source) = rodio::mixer::mixer(
            std::num::NonZero::new(2).unwrap(),
            std::num::NonZero::new(48_000).unwrap(),
        );
        let mut engine = Engine::new(Weak::new());
        engine.generation = 1;
        engine.last_open = Some(Instant::now() - Duration::from_secs(60));
        engine.output = Some(Output::new(mixer, None));
        (engine, source)
    }

    fn enqueue(engine: &mut Engine, queue: &str, sound: &str) {
        engine.handle(AudioCommand::Enqueue {
            queue: queue.into(),
            sound: sound.into(),
        });
    }

    #[test]
    fn lost_output_requeues_clips_it_cut_off() {
        let (mut engine, _source) = dead_engine();
        enqueue(&mut engine, "eew", "EEW");
        enqueue(&mut engine, "pga", "PGA1");
        enqueue(&mut engine, "shindo", "SHINDO1");
        engine.handle(AudioCommand::PlayDirect {
            sound: "REPORT".into(),
        });
        engine.pump();
        enqueue(&mut engine, "pga", "PGA2");
        enqueue(&mut engine, "shindo", "SHINDO0");

        engine.handle(AudioCommand::OutputLost {
            generation: 1,
            error: "device gone".into(),
        });

        assert!(engine.output.is_none());
        assert!(engine.reopen_at.is_some_and(|at| at <= Instant::now()));
        // The clip each queue was playing goes back in front of what waited…
        assert_eq!(
            engine.pending["eew"],
            VecDeque::from(vec!["EEW".to_string()])
        );
        assert_eq!(
            engine.pending["shindo"],
            VecDeque::from(vec!["SHINDO1".to_string(), "SHINDO0".to_string()])
        );
        // …unless a clip waiting behind it preempts it.
        assert_eq!(
            engine.pending["pga"],
            VecDeque::from(vec!["PGA2".to_string()])
        );
        assert_eq!(engine.pending_direct, vec!["REPORT".to_string()]);
    }

    #[test]
    fn loss_from_a_replaced_stream_is_ignored() {
        let (mut engine, _source) = dead_engine();
        engine.handle(AudioCommand::OutputLost {
            generation: 0,
            error: "old stream".into(),
        });
        assert!(engine.output.is_some());
        assert!(engine.reopen_at.is_none());
    }

    #[test]
    fn reopen_waits_out_the_gap_after_a_recent_open() {
        let (mut engine, _source) = dead_engine();
        engine.last_open = Some(Instant::now());
        engine.handle(AudioCommand::OutputLost {
            generation: 1,
            error: "device gone".into(),
        });
        let at = engine.reopen_at.expect("reopen scheduled");
        assert!(at > Instant::now() + REOPEN_GAP / 2);
        assert!(engine.next_wake().is_some_and(|wake| wake <= at));
    }

    #[test]
    fn clips_asked_for_while_reopening_wait_for_the_new_output() {
        let (mut engine, _source) = dead_engine();
        engine.handle(AudioCommand::OutputLost {
            generation: 1,
            error: "device gone".into(),
        });
        enqueue(&mut engine, "shindo", "SHINDO1");
        engine.handle(AudioCommand::PlayDirect {
            sound: "INTENSITY".into(),
        });
        assert_eq!(
            engine.pending["shindo"],
            VecDeque::from(vec!["SHINDO1".to_string()])
        );
        assert_eq!(engine.pending_direct, vec!["INTENSITY".to_string()]);
    }

    #[test]
    fn stop_all_lets_the_next_clip_start_even_if_nothing_drains() {
        let (mut engine, _source) = dead_engine();
        enqueue(&mut engine, "eew", "EEW");
        engine.handle(AudioCommand::PlayDirect {
            sound: "TSUNAMI".into(),
        });
        engine.pump();
        engine.handle(AudioCommand::StopAll);
        enqueue(&mut engine, "eew", "ALERT");
        engine.pump();

        let out = engine.output.as_ref().unwrap();
        assert_eq!(out.queues["eew"].sound.as_deref(), Some("ALERT"));
        assert!(out.direct.is_empty());
        // The second ALERT waits for the first.
        assert_eq!(engine.pending["eew"].len(), 1);
    }
}
