//! The open output stream and everything playing on it.

use std::collections::{HashMap, VecDeque};
use std::error::Error as _;

use rodio::mixer::Mixer;
use rodio::{
    CpalError, CpalErrorKind, DeviceSinkBuilder, DeviceSinkError, MixerDeviceSink, Player,
};

use super::clips::{decode, volume_for};
use super::QUEUES;

/// An open stream on the system default output and the players on its mixer.
/// Dropping it stops everything playing and closes the stream.
pub struct Output {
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

/// The clips a closed output was still playing.
pub struct CutOff {
    /// Each with the queue it came from.
    pub queued: Vec<(&'static str, String)>,
    pub direct: Vec<String>,
}

impl Output {
    /// Opens a stream on the system default output. `on_lost` is called when
    /// the stream stops reaching the default: cpal's default-device stream on
    /// Windows reports a new default as `StreamInvalidated` and none at all as
    /// `DeviceNotAvailable`.
    pub fn open(on_lost: impl Fn(String) + Clone + Send + 'static) -> Result<Self, String> {
        let on_error = move |err: CpalError| match err.kind() {
            // The stream followed the new default by itself (CoreAudio).
            CpalErrorKind::DeviceChanged => log::info!("系統預設輸出換了，音效已經跟過去"),
            // A glitch or a priority hint; the stream plays on.
            CpalErrorKind::Xrun | CpalErrorKind::RealtimeDenied => {}
            _ => on_lost(err.to_string()),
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

        let config = stream.config();
        log::info!(
            "音效輸出：系統預設裝置（{} Hz、{} 聲道）",
            config.sample_rate(),
            config.channel_count()
        );
        let mixer = stream.mixer().clone();
        Ok(Self::new(mixer, Some(stream)))
    }

    /// The players on `mixer`, which `stream` plays.
    pub fn new(mixer: Mixer, stream: Option<MixerDeviceSink>) -> Self {
        let idle = |queue| {
            let player = Player::connect_new(&mixer);
            (
                queue,
                QueuePlayer {
                    player,
                    sound: None,
                },
            )
        };
        Self {
            queues: QUEUES.into_iter().map(idle).collect(),
            direct: Vec::new(),
            preview: None,
            mixer,
            _stream: stream,
        }
    }

    /// Starts the next pending clip of every queue whose player has finished.
    pub fn advance(&mut self, pending: &mut HashMap<&'static str, VecDeque<String>>) {
        for (&queue, qp) in &mut self.queues {
            if !qp.player.empty() {
                continue;
            }
            qp.sound = pending.get_mut(queue).and_then(VecDeque::pop_front);
            if let Some(sound) = &qp.sound {
                play_clip(&qp.player, sound, queue);
            }
        }
    }

    /// Plays a clip on a player of its own, so it may overlap anything else.
    pub fn play_direct(&mut self, sound: String) {
        self.direct.retain(|clip| !clip.player.empty());
        let player = Player::connect_new(&self.mixer);
        play_clip(&player, &sound, "直接播放");
        self.direct.push(Playing { sound, player });
    }

    /// Plays a clip on the preview player, cutting off the preview before it.
    pub fn play_preview(&mut self, sound: &str) {
        let player = Player::connect_new(&self.mixer);
        play_clip(&player, sound, "試聽");
        // Replacing the previous preview drops it, which stops it.
        self.preview = Some(player);
    }

    /// Stops everything playing. Each queue's player is replaced rather than
    /// stopped: a stopped player counts as busy until the mixer drains it, so
    /// the next clip waited for that, and on a stream that has stopped
    /// draining the queue never played again.
    pub fn stop_all(&mut self) {
        for qp in self.queues.values_mut() {
            qp.player = Player::connect_new(&self.mixer);
            qp.sound = None;
        }
        self.direct.clear();
        self.preview = None;
    }

    /// Stops everything and closes the stream. A preview is not worth keeping.
    pub fn close(self) -> CutOff {
        CutOff {
            queued: self
                .queues
                .into_iter()
                .filter(|(_, qp)| !qp.player.empty())
                .filter_map(|(queue, qp)| Some((queue, qp.sound?)))
                .collect(),
            direct: self
                .direct
                .into_iter()
                .filter(|clip| !clip.player.empty())
                .map(|clip| clip.sound)
                .collect(),
        }
    }
}

/// rodio's message plus the cpal error under it, which says what went wrong.
fn describe(e: &DeviceSinkError) -> String {
    match e.source() {
        Some(cause) => format!("{e}：{cause}"),
        None => e.to_string(),
    }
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
