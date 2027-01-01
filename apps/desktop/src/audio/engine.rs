//! What waits to play, and the output it plays on.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::Sender;
use std::sync::Weak;
use std::time::{Duration, Instant};

use super::clips::preempts;
use super::output::Output;
use super::{AudioCommand, QUEUES};

/// How often a queue with a clip waiting checks whether the one ahead of it
/// has finished.
const PUMP: Duration = Duration::from_millis(30);

/// After losing the output, the next open waits until this long after the
/// last one, so a stream that fails as soon as it opens cannot spin the thread.
const REOPEN_GAP: Duration = Duration::from_millis(500);

/// After an open fails, clips asked for within this long do not try again.
const RETRY_GAP: Duration = Duration::from_secs(1);

/// Everything the audio thread owns. The output comes and goes with the
/// device; the clips waiting in the queues outlive it.
pub struct Engine {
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

impl Engine {
    /// `lost` is where an output reports that it no longer reaches the default.
    pub fn new(lost: Weak<Sender<AudioCommand>>) -> Self {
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
    pub fn open(&mut self) -> bool {
        self.generation += 1;
        self.last_open = Some(Instant::now());
        self.reopen_at = None;
        let (generation, lost) = (self.generation, self.lost.clone());
        let opened = Output::open(move |error| {
            if let Some(tx) = lost.upgrade() {
                let _ = tx.send(AudioCommand::OutputLost { generation, error });
            }
        });
        match opened {
            Ok(output) => {
                self.output = Some(output);
                true
            }
            Err(e) => {
                log::error!("開不了系統預設的音訊輸出，下次要播音效時再試：{e}");
                let dropped = self.drop_waiting();
                if dropped > 0 {
                    log::warn!("沒有音訊輸出，{dropped} 個等待中的音效不播");
                }
                false
            }
        }
    }

    /// Empties every queue; how many clips were waiting.
    fn drop_waiting(&mut self) -> usize {
        let queued = self.pending.values_mut().map(|q| q.drain(..).count());
        queued.sum::<usize>() + self.pending_direct.drain(..).count()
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
        let playing = output.close();
        let mut cut = playing.direct.len();
        self.pending_direct.extend(playing.direct);
        for (queue, sound) in playing.queued {
            let Some(pending) = self.pending.get_mut(queue) else {
                continue;
            };
            // Back in the queue it would be pending, so a clip waiting behind
            // it that preempts it wins, as on enqueue.
            let outranked = pending
                .iter()
                .any(|p| preempts(p).contains(&sound.as_str()));
            if !outranked {
                pending.push_front(sound);
                cut += 1;
            }
        }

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

    pub fn reopen_if_due(&mut self) {
        if self.reopen_at.is_some_and(|at| Instant::now() >= at) {
            self.open();
        }
    }

    /// When the thread must wake without a command: a queued clip waits on
    /// the one ahead of it, or a lost output is due to reopen.
    pub fn next_wake(&self) -> Option<Instant> {
        let waiting = self.output.is_some() && self.pending.values().any(|q| !q.is_empty());
        let pump = waiting.then(|| Instant::now() + PUMP);
        match (pump, self.reopen_at) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    /// Advances each queue, then starts the direct clips a lost output cut off.
    pub fn pump(&mut self) {
        let Some(out) = self.output.as_mut() else {
            return;
        };
        out.advance(&mut self.pending);
        for sound in self.pending_direct.drain(..) {
            out.play_direct(sound);
        }
    }

    pub fn handle(&mut self, cmd: AudioCommand) {
        match cmd {
            AudioCommand::Enqueue { queue, sound } => self.enqueue(&queue, sound),
            AudioCommand::PlayDirect { sound } => self.play_direct(sound),
            AudioCommand::Clear { queue } => {
                if let Some(pending) = self.pending.get_mut(queue.as_str()) {
                    pending.clear();
                }
            }
            AudioCommand::StopAll => {
                let waiting = self.drop_waiting();
                log::info!("停止所有音效：播放中的停掉，排隊中的 {waiting} 個清掉");
                if let Some(out) = self.output.as_mut() {
                    out.stop_all();
                }
            }
            AudioCommand::Preview { sound } => self.preview(&sound),
            AudioCommand::OutputLost { generation, error } => self.lose(generation, &error),
        }
    }

    fn enqueue(&mut self, queue: &str, sound: String) {
        if !self.pending.contains_key(queue) {
            log::warn!("沒有 {queue} 這個佇列，{sound} 不播");
            return;
        }
        if !self.ready() {
            log::warn!("沒有音訊輸出，{sound} 不播（{queue}）");
            return;
        }
        let Some(pending) = self.pending.get_mut(queue) else {
            return;
        };
        // Evict pending lower-priority clips this clip preempts.
        let evict = preempts(&sound);
        let before = pending.len();
        pending.retain(|p| !evict.contains(&p.as_str()));
        if pending.len() < before {
            log::debug!(
                "{queue} 佇列：{sound} 取代了 {} 個還沒播的較低優先音效",
                before - pending.len()
            );
        }
        // ALERT double-plays (audio.js:44-47).
        if sound == "ALERT" {
            pending.push_back(sound.clone());
        }
        pending.push_back(sound);
    }

    fn play_direct(&mut self, sound: String) {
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

    fn preview(&mut self, sound: &str) {
        if !self.ready() {
            log::warn!("沒有音訊輸出，試聽 {sound} 不播");
            return;
        }
        match self.output.as_mut() {
            Some(out) => out.play_preview(sound),
            None => log::warn!("音效輸出正在重新開啟，試聽 {sound} 略過"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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

        let playing = engine.output.take().unwrap().close();
        assert_eq!(playing.queued, [("eew", "ALERT".to_string())]);
        assert!(playing.direct.is_empty());
        // The second ALERT waits for the first.
        assert_eq!(engine.pending["eew"].len(), 1);
    }

    #[test]
    fn alert_preempts_eew_and_double_plays() {
        let (mut engine, _source) = dead_engine();
        enqueue(&mut engine, "eew", "EEW");
        enqueue(&mut engine, "eew", "ALERT");
        assert_eq!(engine.pending["eew"], ["ALERT", "ALERT"]);
    }

    #[test]
    fn pga2_evicts_pending_pga1() {
        let (mut engine, _source) = dead_engine();
        enqueue(&mut engine, "pga", "PGA1");
        enqueue(&mut engine, "pga", "PGA2");
        assert_eq!(engine.pending["pga"], ["PGA2"]);
    }
}
