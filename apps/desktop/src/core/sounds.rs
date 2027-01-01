//! Which clip each event plays: in its queue, or at once over whatever is
//! playing. The queues, priorities and volumes are the audio engine's
//! (src/audio); speech is separate (spoken.rs).

use super::event::Event;
use super::{Effect, Engine};

impl Engine {
    pub(super) fn sounds_on(&mut self, event: &Event) {
        let (setting, sound, queue) = match event {
            Event::EewRelease(eew) if !eew.alert() => ("EEW", "EEW", "eew"),
            Event::EewRelease(_) | Event::EewAlert(_) => ("EEW2", "ALERT", "eew"),
            Event::EewUpdate(_) => {
                log::debug!(target: "audio", "清空 update 佇列裡還沒播的音效");
                self.effect(Effect::ClearQueue("update"));
                ("Update", "UPDATE", "update")
            }
            Event::RtsPga1 => ("PGA1", "PGA1", "pga"),
            Event::RtsPga2 => ("PGA2", "PGA2", "pga"),
            Event::RtsShindo0 => ("Shindo0", "SHINDO0", "shindo"),
            Event::RtsShindo1 => ("Shindo1", "SHINDO1", "shindo"),
            Event::RtsShindo2 => ("Shindo2", "SHINDO2", "shindo"),
            Event::ReportRelease { .. } => ("Report", "REPORT", ""),
            Event::LpgmRelease(_) | Event::IntensityRelease(_) | Event::IntensityUpdate(_) => {
                ("PAlert", "INTENSITY", "")
            }
            _ => return,
        };
        if !self.config.on(&format!("sound-effects-{setting}")) {
            log::debug!(target: "audio", "音效設定 sound-effects-{setting} 關閉，這次不播");
        } else if queue.is_empty() {
            log::info!(target: "audio", "播放音效：{sound}");
            self.effect(Effect::Play(sound));
        } else {
            log::info!(target: "audio", "音效排入 {queue} 佇列：{sound}");
            self.effect(Effect::Enqueue(queue, sound));
        }
    }
}
