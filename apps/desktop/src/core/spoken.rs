//! What the app says aloud, in Mandarin. The voice is the system's
//! (src/speech.rs); this is what it is given to read, and when.

use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use chrono::{Datelike, Timelike};

use super::event::Event;
use super::types::{Eew, Intensity, Lpgm, Report};
use super::{geo, level, text, Effect, Engine};

/// How long an update is shown when there is no speech to wait for.
const UNSPOKEN_UPDATE: Duration = Duration::from_secs(15);

/// An EEW, and what has been said of it.
struct Told {
    id: String,
    loc: String,
    max: i64,
    said_loc: String,
    said_max: i64,
}

/// What an announcement holds up until it is over.
enum Waiting {
    AreaAlert,
    /// The report update on the map.
    Report(String),
}

#[derive(Default)]
pub struct Spoken {
    eews: Vec<Told>,
    waiting: HashMap<u64, Waiting>,
    tokens: u64,
}

/// `9月17日12點5分`
fn spoken_time(ms: i64) -> String {
    let t = text::local(ms);
    format!("{}月{}日{}點{}分", t.month(), t.day(), t.hour(), t.minute())
}

/// What the voices read wrong, spelled as it should sound.
fn pronunciation(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    // 2.3 is 二點3, but the 2 of 12.3 stays part of its 12.
    while let Some(at) = rest.find("2.") {
        out.push_str(&rest[..at]);
        let whole = !out.ends_with(|c: char| c.is_ascii_digit());
        out.push_str(if whole { "二點" } else { "2點" });
        rest = &rest[at + 2..];
    }
    out.push_str(rest);
    out.replace(".2", "點二")
        .replace("三地門", "三弟門")
        .replace('.', "點")
        .replace('為', "圍")
}

/// The three highest levels anything was felt at, each with its places.
fn levels(places: &BTreeMap<i64, Vec<String>>, name: impl Fn(i64) -> String) -> String {
    let felt = places.iter().rev().filter(|(&level, _)| level >= 1);
    felt.take(3)
        .enumerate()
        .map(|(n, (&level, places))| {
            let lead = ["這次地震，最大", "此外", ""][n];
            format!("，{lead}{} 地區 {}", name(level), places.join("，"))
        })
        .collect()
}

fn report_text(report: &Report, update: bool) -> String {
    let mut places: BTreeMap<i64, Vec<String>> = BTreeMap::new();
    let mut max = 0;
    for (county, there) in &report.list.0 {
        max = max.max(there.int);
        for (town, at) in &there.town.0 {
            let place = format!("{county}{town}");
            places.entry(at.int).or_default().push(place);
        }
    }
    let summary = [
        if update {
            "地震報告更新".into()
        } else {
            "地震報告".into()
        },
        spoken_time(report.time),
        format!("發生最大震度 {} 地震", level::name(max)),
        format!("震央位於 {}", text::place(&report.loc)),
        format!("震央深度為 {}公里", report.depth),
        format!("地震規模為 {:.1}", report.mag),
    ]
    .join("，");
    let felt = levels(&places, |i| format!("震度 {}", level::name(i)));
    pronunciation(&(summary + &felt))
}

impl Engine {
    pub(super) fn spoken_start(&mut self) {
        self.every(Duration::from_secs(3), Engine::tell_eews);
    }

    fn speaks(&self) -> bool {
        self.config.on("other-tts")
    }

    /// Say `text` after what is being said, or in its place.
    fn say(&mut self, text: String, interrupt: bool, waiting: Option<Waiting>) {
        if !self.speaks() {
            log::debug!(target: "speech", "語音設定關閉，不念：{text}");
            return;
        }
        let how = if interrupt {
            "（插隊，先停掉正在念的）"
        } else {
            ""
        };
        log::info!(target: "speech", "語音{how}：{text}");
        let token = waiting.map(|waiting| {
            let spoken = &mut self.spoken;
            spoken.tokens += 1;
            spoken.waiting.insert(spoken.tokens, waiting);
            spoken.tokens
        });
        self.effect(Effect::Say {
            text,
            interrupt,
            token,
        });
    }

    /// Drop what is being said and what is queued — at a live/replay boundary.
    pub(super) fn stop_speech(&mut self) {
        log::info!(target: "speech", "停止語音（念到一半的與排隊中的）");
        self.effect(Effect::StopSpeech);
    }

    /// An announcement is over: said, cut off, or never started.
    pub(super) fn speech_over(&mut self, token: u64) {
        if let Some(Waiting::Report(id)) = self.spoken.waiting.remove(&token) {
            self.emit(Event::ReportSpeechEnd(id));
        }
    }

    pub(super) fn spoken_on(&mut self, event: &Event) {
        match event {
            Event::EewRelease(eew) | Event::EewUpdate(eew) => self.hear_eew(eew),
            Event::EewEnd(eew) => self.spoken.eews.retain(|told| told.id != eew.id),
            Event::NewAreaAlert(cities) => {
                let text = format!("緊急地震速報，{}，慎防強烈搖晃", cities.join("、"));
                self.say(text, true, Some(Waiting::AreaAlert));
            }
            Event::IntensityRelease(report) | Event::IntensityUpdate(report) => {
                self.say_intensity(report);
            }
            Event::LpgmRelease(report) => self.say_lpgm(report),
            // An update stays on the map until its announcement ends (see
            // reports.rs), so the end is always reported: when spoken, when cut
            // off, or — with speech off — after as long as reading it would take.
            Event::ReportRelease { report, update } => {
                let id = report.id.clone();
                if !self.speaks() {
                    if *update {
                        self.after(UNSPOKEN_UPDATE, move |e| e.emit(Event::ReportSpeechEnd(id)));
                    }
                    return;
                }
                let waiting = update.then_some(Waiting::Report(id));
                self.say(report_text(report, *update), true, waiting);
            }
            _ => {}
        }
    }

    fn hear_eew(&mut self, eew: &Eew) {
        let eews = &mut self.spoken.eews;
        let known = eews.iter().position(|told| told.id == eew.id);
        let n = known.unwrap_or_else(|| {
            eews.push(Told {
                id: eew.id.clone(),
                loc: String::new(),
                max: 0,
                said_loc: String::new(),
                said_max: -1,
            });
            eews.len() - 1
        });
        eews[n].loc = eew.eq.loc.clone();
        eews[n].max = eew.eq.max;
    }

    /// Say where, once, and the expected intensity each time it has risen. Not
    /// over the call to take cover.
    pub(super) fn tell_eews(&mut self) {
        let waiting = &self.spoken.waiting;
        let covering = waiting.values().any(|w| matches!(w, Waiting::AreaAlert));
        if !self.speaks() || covering {
            return;
        }
        let mut lines = Vec::new();
        for told in &mut self.spoken.eews {
            if told.max <= told.said_max {
                continue;
            }
            if told.loc != told.said_loc {
                told.said_loc = told.loc.clone();
                lines.push(format!("{}發生地震", told.loc));
            }
            told.said_max = told.max;
            let max = match told.max {
                0 => "不明".to_string(),
                max => level::label(max).replace('⁻', "弱").replace('⁺', "強"),
            };
            lines.push(format!("預估最大震度{max}"));
        }
        for line in lines {
            self.say(line, false, None);
        }
    }

    fn say_intensity(&mut self, report: &Intensity) {
        if self.surveyed() >= report.max {
            return;
        }
        let highest = report.area.keys().last().copied().unwrap_or(0);
        let max = highest.max(report.max);
        let cities = report
            .area
            .get(&max)
            .map_or(Vec::new(), |c| geo::cities_of(c));
        let mut text = format!("震度速報，震度{}", level::label(max.into()));
        if !cities.is_empty() {
            text = format!("{text}，{}", cities.join("、"));
        }
        self.say(text, false, None);
    }

    fn say_lpgm(&mut self, report: &Lpgm) {
        let mut places: BTreeMap<i64, Vec<String>> = BTreeMap::new();
        let (mut max, mut city) = (0, "");
        for station in report.list.iter().filter(|s| s.lpgm != 0) {
            let Some(place) = self.legacy_place(&station.id) else {
                continue;
            };
            places.entry(station.lpgm).or_default().push(place.name());
            if station.lpgm > max {
                (max, city) = (station.lpgm, place.city);
            }
        }
        let time = spoken_time(report.id);
        let summary =
            format!("長週期地震動觀測資訊，{time}，{city}觀測到最大長週期地震動階級{max}");
        let felt = levels(&places, |i| format!("長週期地震動階級 {i}"));
        self.say(pronunciation(&(summary + &felt)), true, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_is_read_with_its_three_highest_levels() {
        let report: Report = serde_json::from_value(serde_json::json!({
            "id": "115081-2026", "loc": "花蓮縣政府南方 30.2 公里 (位於花蓮縣近海)",
            "mag": 5.2, "depth": 12.5, "time": 1789617600000i64,
            "list": {
                "花蓮縣": {"int": 5, "town": {"秀林鄉": {"int": 5}, "花蓮市": {"int": 4}}},
                "屏東縣": {"int": 3, "town": {"三地門鄉": {"int": 3}, "恆春鎮": {"int": 1}}},
            },
        }))
        .unwrap();
        let text = report_text(&report, true);
        assert!(text.starts_with("地震報告更新，"), "{text}");
        assert!(
            text.contains("震央位於 花蓮縣近海，震央深度圍 12點5公里，地震規模圍 5點二"),
            "{text}"
        );
        assert!(
            text.ends_with(
                "，這次地震，最大震度 5弱 地區 花蓮縣秀林鄉，此外震度 4級 地區 花蓮縣花蓮市，震度 3級 地區 屏東縣三弟門鄉"
            ),
            "{text}"
        );
    }
}
