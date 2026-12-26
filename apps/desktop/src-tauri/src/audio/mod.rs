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

mod clips;
mod engine;
mod output;

use std::sync::mpsc::{self, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Weak};
use std::thread;
use std::time::{Duration, Instant};

use engine::Engine;

const QUEUES: [&str; 4] = ["eew", "pga", "shindo", "update"];

/// Commands that arrive within this long of each other are handled together,
/// up to [`BATCH_MAX`] after the first. See [`handle_batch`].
const BATCH_QUIET: Duration = Duration::from_millis(10);
const BATCH_MAX: Duration = Duration::from_millis(30);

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

    fn send(&self, cmd: AudioCommand) {
        let _ = self.tx.send(cmd);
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
        let received = match engine.next_wake() {
            Some(at) => rx.recv_timeout(at.saturating_duration_since(Instant::now())),
            None => rx.recv().map_err(RecvTimeoutError::from),
        };
        match received {
            Ok(cmd) => {
                engine.handle(cmd);
                if handle_batch(&rx, &mut engine).is_err() {
                    return;
                }
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return,
        }

        engine.reopen_if_due();
        engine.pump();
    }
}

/// Commands sent together are handled together, so a later one can still evict
/// an earlier one before it starts — RtsShindo2 dropping RtsShindo1 from the
/// same RTS frame. The 30 ms poll this replaces did that by accident, for
/// commands inside one tick; this gathers until the channel has been quiet for
/// BATCH_QUIET, never past the old poll's worst case. An error once the
/// [`AudioEngine`] is gone.
fn handle_batch(rx: &Receiver<AudioCommand>, engine: &mut Engine) -> Result<(), RecvTimeoutError> {
    let until = Instant::now() + BATCH_MAX;
    loop {
        let left = until.saturating_duration_since(Instant::now());
        match rx.recv_timeout(BATCH_QUIET.min(left)) {
            Ok(cmd) => engine.handle(cmd),
            Err(RecvTimeoutError::Timeout) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

// ---------------------------------------------------------------------------
// Tauri commands
// ---------------------------------------------------------------------------

#[tauri::command]
pub fn audio_enqueue(engine: tauri::State<'_, AudioEngine>, queue: String, sound: String) {
    engine.send(AudioCommand::Enqueue { queue, sound });
}

#[tauri::command]
pub fn audio_play(engine: tauri::State<'_, AudioEngine>, sound: String) {
    engine.send(AudioCommand::PlayDirect { sound });
}

#[tauri::command]
pub fn audio_clear(engine: tauri::State<'_, AudioEngine>, queue: String) {
    engine.send(AudioCommand::Clear { queue });
}

#[tauri::command]
pub fn audio_stop_all(engine: tauri::State<'_, AudioEngine>) {
    engine.send(AudioCommand::StopAll);
}

#[tauri::command]
pub fn audio_preview(engine: tauri::State<'_, AudioEngine>, sound: String) {
    engine.send(AudioCommand::Preview { sound });
}
