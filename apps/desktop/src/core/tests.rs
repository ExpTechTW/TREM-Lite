//! What the engine does with what comes in, on a clock that stands still. Time
//! passes only where a test says so, and nothing is asked of the network.

use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::json;

use super::types::*;
use super::view::{Dot, Scale};
use super::*;

const T0: i64 = 1_790_000_000_000;

/// An event as the tests compare it: only those about something in force, and
/// the alerts. A station frame is not one of them.
pub fn written(event: &Event) -> Option<String> {
    let eew = |kind: &str, e: &Eew| Some(format!("{kind} {}#{}", e.id, e.serial));
    match event {
        Event::EewRelease(e) => eew("EewRelease", e),
        Event::EewUpdate(e) => eew("EewUpdate", e),
        Event::EewAlert(e) => eew("EewAlert", e),
        Event::EewCancel(e) => eew("EewCancel", e),
        Event::EewEnd(e) => eew("EewEnd", e),
        Event::NewAreaAlert(cities) => Some(format!("NewAreaAlert {}", cities.join(","))),
        Event::IntensityRelease(r) => Some(format!("IntensityRelease #{}", r.serial)),
        Event::IntensityUpdate(r) => Some(format!("IntensityUpdate #{}", r.serial)),
        Event::IntensityEnd(r) => Some(format!("IntensityEnd #{}", r.serial)),
        Event::LpgmRelease(r) => Some(format!("LpgmRelease {}", r.id)),
        Event::ReportSpeechEnd(id) => Some(format!("ReportSpeechEnd {id}")),
        Event::Offline(offline) => Some(format!("Offline {offline}")),
        Event::RtsPga1 => Some("RtsPga1".into()),
        Event::RtsPga2 => Some("RtsPga2".into()),
        Event::RtsShindo0 => Some("RtsShindo0".into()),
        Event::RtsShindo1 => Some("RtsShindo1".into()),
        Event::RtsShindo2 => Some("RtsShindo2".into()),
        _ => None,
    }
}

struct Bench {
    e: Engine,
    jobs: Receiver<Job>,
    effects: Arc<Mutex<Vec<String>>>,
}

fn describe(effect: Effect) -> Option<String> {
    Some(match effect {
        Effect::Show(_) => return None,
        Effect::Camera(Camera::Home) => "camera home".into(),
        Effect::Camera(Camera::Places(p)) => format!("camera {}", p.len()),
        Effect::Surface { critical, pip } => format!("surface {critical} {pip}"),
        Effect::HideSettings => "hide settings".into(),
        Effect::Enqueue(queue, sound) => format!("enqueue {queue} {sound}"),
        Effect::Play(sound) => format!("play {sound}"),
        Effect::ClearQueue(queue) => format!("clear {queue}"),
        Effect::StopSounds => "stop sounds".into(),
        Effect::Notify { title, body } => format!("notify {title}｜{body}"),
        Effect::Say {
            text, interrupt, ..
        } => format!("say {interrupt} {text}"),
        Effect::StopSpeech => "stop speech".into(),
        Effect::OpenUrl(url) => format!("open {url}"),
        Effect::Restart => "restart".into(),
    })
}

/// Two stations a town apart in the first city, and one in the second.
fn stations() -> Stations {
    let stand = |t: &geo::Town| Station {
        info: vec![StationInfo {
            code: t.code,
            lat: t.at.lat,
            lon: t.at.lon,
        }],
        ..Station::default()
    };
    let cities = geo::cities();
    [
        ("A".to_string(), stand(&cities[0].towns[0])),
        ("B".to_string(), stand(&cities[0].towns[1])),
        ("C".to_string(), stand(&cities[1].towns[0])),
    ]
    .into()
}

impl Bench {
    fn new() -> Self {
        clock::TEST.set(Some(T0));
        let (tx, jobs) = channel();
        let effects = Arc::new(Mutex::new(Vec::new()));
        let kept = effects.clone();
        let out = move |effect| kept.lock().unwrap().extend(describe(effect));
        let mut config = Config::default();
        config.set_station("B");
        let mut e = Engine::new(Handle(tx), Box::new(out), Arc::new(config), false);
        e.stations = Arc::new(stations());
        Self { e, jobs, effects }
    }

    fn pass(&mut self, ms: i64) {
        clock::TEST.set(Some(clock::real_now() + ms));
    }

    /// Wait for one answer from another thread and take it.
    fn answer(&mut self) {
        let job = self.jobs.recv_timeout(Duration::from_secs(20)).unwrap();
        job(&mut self.e);
    }

    fn events(&mut self) -> Vec<String> {
        std::mem::take(&mut self.e.heard)
    }

    fn effects(&mut self) -> Vec<String> {
        std::mem::take(&mut *self.effects.lock().unwrap())
    }

    fn view(&mut self) -> Arc<View> {
        self.e.publish();
        self.e.shown.clone()
    }

    /// A frame with these stations: id, intensity, PGA, alert.
    fn frame(&mut self, stations: &[(&str, f64, f64, bool)]) {
        let list: serde_json::Map<_, _> = stations
            .iter()
            .map(|&(id, i, pga, alert)| {
                let reading = json!({"i": i, "pga": pga, "alert": i64::from(alert)});
                (id.to_string(), reading)
            })
            .collect();
        let payload = json!({"ts": clock::real_now(), "stations": list});
        let frame = rts_frame::read(payload.as_object().unwrap(), &self.e.stations);
        self.e.active.rts = frame.map(Arc::new);
        self.e.emit(Event::Rts);
    }

    fn quiet_frame(&mut self) {
        self.frame(&[("A", -0.5, 0.3, false), ("B", 0.1, 0.8, false)]);
    }
}

fn eew(serial: i64, status: i64) -> Eew {
    Eew {
        id: "1".into(),
        author: "cwa".into(),
        serial,
        status,
        time: T0 - 5_000,
        eq: Quake {
            lat: 23.9,
            lon: 121.6,
            depth: 10.0,
            mag: 6.5,
            max: 5,
            loc: "花蓮縣近海".into(),
            time: T0 - 10_000,
            ..Quake::default()
        },
        ..Eew::default()
    }
}

// ─── EEWs ───────────────────────────────────────────────────────────────────

#[test]
fn an_eew_is_released_once_and_updated_by_a_newer_serial_only() {
    let mut b = Bench::new();
    for serial in [1, 1, 3, 2] {
        b.e.process_eews(vec![eew(serial, 0)]);
    }
    assert_eq!(b.events(), ["EewRelease 1#1", "EewUpdate 1#3"]);
    assert_eq!(b.e.active.eews.len(), 1);
    assert_eq!(b.e.active.eews[0].serial, 3);
}

#[test]
fn the_serial_an_eew_is_first_seen_with_counts_as_taken() {
    let mut b = Bench::new();
    b.e.process_eews(vec![eew(3, 0)]);
    b.e.process_eews(vec![eew(3, 0)]);
    assert_eq!(b.events(), ["EewRelease 1#3"]);
}

#[test]
fn another_agencys_eew_is_not_shown() {
    let mut b = Bench::new();
    b.e.process_eews(vec![Eew {
        author: "jma".into(),
        ..eew(1, 0)
    }]);
    assert!(b.events().is_empty() && b.e.active.eews.is_empty());
}

#[test]
fn an_update_that_raises_an_eew_to_an_alert_says_so_once() {
    let mut b = Bench::new();
    b.e.process_eews(vec![eew(1, 0)]);
    b.e.process_eews(vec![eew(2, 1)]);
    b.e.process_eews(vec![eew(3, 1)]);
    let sent = [
        "EewRelease 1#1",
        "EewUpdate 1#2",
        "EewAlert 1#2",
        "EewUpdate 1#3",
    ];
    assert_eq!(b.events(), sent);
}

#[test]
fn a_cancelled_eew_ends_60_s_after_the_cancellation() {
    let mut b = Bench::new();
    b.e.process_eews(vec![eew(1, 0)]);
    b.e.process_eews(vec![eew(2, 3)]);
    assert_eq!(
        b.events(),
        ["EewRelease 1#1", "EewUpdate 1#2", "EewCancel 1#2"]
    );
    b.pass(60_000);
    b.e.process_eews(vec![]);
    assert!(b.events().is_empty());
    b.pass(1);
    b.e.process_eews(vec![]);
    assert_eq!(b.events(), ["EewEnd 1#2"]);
    assert!(b.e.active.eews.is_empty());
}

#[test]
fn an_eew_ends_240_s_after_its_shake_and_the_same_serial_does_not_bring_it_back() {
    let mut b = Bench::new();
    b.e.process_eews(vec![eew(1, 0)]);
    b.events();
    b.pass(230_001);
    b.e.process_eews(vec![eew(1, 0)]);
    assert_eq!(b.events(), ["EewEnd 1#1"]);
    assert!(b.e.active.eews.is_empty());
}

#[test]
fn a_newer_serial_shows_an_eew_that_ended_here_again() {
    let mut b = Bench::new();
    b.e.process_eews(vec![eew(1, 3)]);
    b.e.process_eews(vec![]);
    assert_eq!(b.events(), ["EewRelease 1#1", "EewEnd 1#1"]);
    b.e.process_eews(vec![eew(2, 1)]);
    assert_eq!(b.events(), ["EewUpdate 1#2", "EewAlert 1#2"]);
    assert_eq!(b.e.active.eews.len(), 1);
}

#[test]
fn an_eew_older_than_240_s_is_nothing() {
    let mut b = Bench::new();
    b.pass(600_000);
    b.e.process_eews(vec![eew(1, 0)]);
    assert!(b.events().is_empty() && b.e.active.eews.is_empty());
}

// ─── shake and long-period reports ──────────────────────────────────────────

fn shake(serial: i64, area: Area) -> Intensity {
    Intensity {
        id: T0 - 20_000,
        serial,
        max: 3,
        area,
        ..Intensity::default()
    }
}

#[test]
fn a_shake_report_is_updated_only_when_its_area_changes() {
    let mut b = Bench::new();
    b.e.process_intensity(vec![shake(1, [(3, vec![260])].into())]);
    b.e.process_intensity(vec![shake(2, [(3, vec![260])].into())]);
    // Serial 2 was taken above.
    b.e.process_intensity(vec![shake(2, [(4, vec![260])].into())]);
    b.e.process_intensity(vec![shake(3, [(4, vec![260])].into())]);
    assert_eq!(b.events(), ["IntensityRelease #1", "IntensityUpdate #3"]);
}

#[test]
fn a_shake_report_ends_600_s_after_its_shake() {
    let mut b = Bench::new();
    b.e.process_intensity(vec![shake(1, [(3, vec![260])].into())]);
    b.events();
    b.pass(580_001);
    b.e.process_intensity(vec![]);
    assert_eq!(b.events(), ["IntensityEnd #1"]);
    b.e.process_intensity(vec![shake(2, [(4, vec![260])].into())]);
    assert!(b.events().is_empty());
}

#[test]
fn a_long_period_report_is_released_once_and_drops_after_600_s() {
    let mut b = Bench::new();
    let list: Vec<Lpgm> = serde_json::from_value(json!([
        {"id": "77", "time": 1, "list": [{"id": 1, "lpgm": 2}]},
        {"id": 77, "time": 1, "list": []},
        {"id": 0, "time": 1, "list": []},
    ]))
    .unwrap();
    b.e.process_lpgm(list);
    assert_eq!(b.events(), ["LpgmRelease 77"]);
    assert_eq!(b.e.active.lpgm[0].time, T0);
    b.pass(600_001);
    b.e.process_lpgm(vec![]);
    assert!(b.e.active.lpgm.is_empty() && b.events().is_empty());
}

// ─── the whole of it ────────────────────────────────────────────────────────

#[test]
fn quiet_stations_are_dots_only_when_the_user_wants_them() {
    let mut b = Bench::new();
    b.quiet_frame();
    let view = b.view();
    assert!(view.map.dots.is_empty(), "the idle map shows the report");
    let own = view.panel.station.as_ref().unwrap();
    assert_eq!((own.i, own.pga), (0.1, 0.8));
    assert_eq!(
        own.place,
        geo::town_of(geo::cities()[0].towns[1].code).unwrap().name()
    );

    let mut config = (*b.e.config).clone();
    config.set_idle_map(IdleMap::Rts);
    b.e.set_config(Arc::new(config));
    assert_eq!(b.view().map.dots.len(), 2);
    assert!(b.events().is_empty());
}

#[test]
fn a_trigger_sounds_shows_itself_and_moves_the_camera() {
    let mut b = Bench::new();
    b.quiet_frame();
    b.effects();
    b.frame(&[
        ("A", 4.2, 60.0, true),
        ("B", 1.2, 3.0, true),
        ("C", 0.0, 0.2, false),
    ]);

    assert_eq!(b.events(), ["RtsPga1", "RtsShindo2"]);
    let effects = b.effects();
    for wanted in [
        "enqueue pga PGA1",
        "enqueue shindo SHINDO2",
        "notify 🟥 強震檢測｜請注意今後的資訊。",
        "hide settings",
        "surface true true",
        "camera 2",
    ] {
        assert!(effects.iter().any(|e| e == wanted), "{wanted}: {effects:?}");
    }

    let view = b.view();
    let icons = |view: &View| {
        let icon = |d: &&Dot| matches!(d, Dot::Triggered { .. });
        view.map.dots.iter().filter(icon).count()
    };
    assert_eq!((icons(&view), view.map.dots.len()), (2, 3));
    assert_eq!(view.panel.trigger.as_ref().unwrap().max, 4);
    assert_eq!(view.panel.max_level, 4);
    assert_eq!((view.panel.triggered, view.panel.max_pga), (2, 60.0));
    assert!(!view.map.boxes.is_empty() && !view.panel.unstable);

    // The alert ends; the ranking remembers it for a minute.
    b.quiet_frame();
    let view = b.view();
    assert!(view.map.boxes.is_empty());
    assert_eq!((view.panel.ranking.len(), view.panel.max_level), (2, 0));
    b.e.refresh_eew_box(); // its next turn
    assert!(b.view().panel.trigger.is_none());

    // A second one so soon means the readings are unstable.
    b.pass(20_000);
    b.frame(&[("A", 2.0, 5.0, true)]);
    assert!(b.view().panel.unstable);
}

#[test]
fn an_eew_colours_the_towns_until_it_ends() {
    crate::ml_intensity::load_for_tests();
    let mut b = Bench::new();
    b.quiet_frame();
    b.e.process_eews(vec![eew(1, 0)]);
    b.answer();
    let sent = b.events();
    assert_eq!(sent[0], "EewRelease 1#1");
    assert!(
        sent[1].starts_with("NewAreaAlert ") && sent[1].contains("花蓮縣"),
        "{sent:?}"
    );

    let view = b.view();
    assert!(view.map.expected >= 5 && view.map.towns.levels.len() > 300);
    assert_eq!(view.panel.eew.as_ref().unwrap().unit, "CWA");
    let effects = b.effects();
    let told = "notify ⚠️ 地震速報 1報｜";
    assert!(effects.iter().any(|e| e.starts_with(told)), "{effects:?}");
    assert!(effects.iter().any(|e| e == "enqueue eew EEW"));

    // Said once: where, and how strong; again only when it is stronger.
    b.e.tell_eews();
    b.e.speech_over(1); // the call to take cover
    b.effects();
    b.e.tell_eews();
    b.e.tell_eews();
    assert_eq!(
        b.effects(),
        ["say false 花蓮縣近海發生地震", "say false 預估最大震度5弱"]
    );

    b.pass(240_000);
    b.e.process_eews(vec![]);
    let view = b.view();
    assert_eq!((view.map.expected, view.map.towns.levels.len()), (0, 0));
    assert!(view.panel.eew.is_none() && view.map.eews.is_empty());
}

#[test]
fn an_estimate_for_a_report_already_replaced_is_dropped() {
    let mut b = Bench::new();
    b.e.process_eews(vec![eew(1, 0)]);
    b.e.process_eews(vec![eew(2, 0)]);
    b.e.process_eews(vec![eew(3, 3)]);
    b.pass(60_001);
    b.e.process_eews(vec![]);
    for _ in 0..3 {
        b.answer();
    }
    assert_eq!(b.view().map.expected, 0);
}

#[test]
fn a_shake_report_lies_over_the_map_for_a_while() {
    let mut b = Bench::new();
    b.quiet_frame();
    let code = geo::cities()[0].towns[0].code;
    b.e.process_intensity(vec![shake(1, [(3, vec![code])].into())]);
    let view = b.view();
    let overlay = view.map.overlay.as_ref().unwrap();
    assert_eq!((overlay.scale, overlay.marks.len()), (Scale::Intensity, 1));
    assert_eq!(view.map.towns.levels[&code], 3);
    assert_eq!(view.panel.survey, Some((T0 - 20_000, 3)));
    let effects = b.effects();
    assert!(effects.iter().any(|e| e == "play INTENSITY"), "{effects:?}");
    assert!(effects
        .iter()
        .any(|e| e.starts_with("say false 震度速報，震度3，")));

    // Its timer runs out.
    let timer = b.e.timers.pop().unwrap();
    (timer.job)(&mut b.e);
    let view = b.view();
    assert!(view.map.overlay.is_none() && view.map.towns.levels.is_empty());
    assert!(view.panel.survey.is_some(), "the survey card stays");
}

#[test]
fn nothing_crosses_from_live_to_a_replay() {
    let mut b = Bench::new();
    b.frame(&[("A", 4.2, 60.0, true)]);
    b.e.process_eews(vec![eew(1, 0)]);
    b.answer();
    b.events();
    b.effects();
    let report = Report {
        id: "115001-2026".into(),
        time: T0 - 3_600_000,
        ..Report::default()
    };
    b.e.replay_report(&report);
    assert_eq!(b.events(), ["EewEnd 1#1"]);
    let effects = b.effects();
    assert!(effects.contains(&"stop sounds".into()) && effects.contains(&"stop speech".into()));
    let view = b.view();
    assert_eq!(view.panel.mode, Mode::Report);
    assert_eq!(view.panel.replayed.as_deref(), Some("115001-2026"));
    assert!(view.panel.eew.is_none() && view.panel.trigger.is_none());
    assert!(view.map.towns.levels.is_empty() && view.panel.ranking.is_empty());
    assert!(b.e.active.eews.is_empty() && !b.e.active.rts_alert);
}

#[test]
fn a_module_that_fails_does_not_take_the_others_down() {
    let mut b = Bench::new();
    b.e.guarded("test", |_| panic!("expected by the test"));
    b.quiet_frame();
    assert!(b.view().panel.station.is_some());
}
