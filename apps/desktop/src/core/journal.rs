//! Every event in the log: warnings, shake reports, long-period reports,
//! reports, station alerts, replays, the window, updates. Heard first
//! ([`super::event::HANDLERS`]), so the log says what happened before what each
//! module did about it.

use std::time::{Duration, Instant};

use super::event::Event;
use super::types::{eew_status, Area, Eew, Mode, Report, RtsFrame};
use super::{clock, geo, level, text, Engine};

/// How often the station frames, two a second, are summed up in one line.
const SUMMARY: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Journal {
    /// Whether a first live frame has come since the app started.
    had_data: bool,
    /// The frames since the last summary, and when that was.
    frames: u32,
    since: Option<Instant>,
    /// The trigger as last written: stations, level, PGA, boxes.
    trigger: Option<(usize, i64, i64, usize)>,
}

/// `MM/DD HH:MM:SS`
fn when(ms: i64) -> String {
    if ms == 0 {
        return "?".into();
    }
    text::local(ms).format("%m/%d %H:%M:%S").to_string()
}

fn place(code: u32) -> String {
    geo::town_of(code).map_or_else(|| code.to_string(), |p| p.name())
}

fn eew(kind: &str, e: &Eew) -> String {
    let status = match e.status {
        0 => "預警".to_string(),
        eew_status::ALERT => "警報".to_string(),
        eew_status::CANCEL => "取消".to_string(),
        n => format!("status {n}"),
    };
    let last = if e.last { "（最終報）" } else { "" };
    let eq = &e.eq;
    format!(
        "地震預警 {kind} {} 第 {} 報｜{} {status}{last}｜{} ({}, {})｜M{} 深 {} km｜預估最大 {}｜發震 {}",
        e.id,
        e.serial,
        e.author,
        eq.loc,
        eq.lat,
        eq.lon,
        eq.mag,
        eq.depth,
        level::label(eq.max),
        when(eq.time)
    )
}

/// How many towns at each level, and the names of those at the highest.
fn areas(area: &Area) -> String {
    let Some((&top, towns)) = area.last_key_value() else {
        return "無區域資料".into();
    };
    let label = |i: u8| level::label(i.into());
    let counts: Vec<String> = area
        .iter()
        .rev()
        .map(|(&i, towns)| format!("{}×{}", label(i), towns.len()))
        .collect();
    let names: Vec<String> = towns.iter().take(12).map(|&code| place(code)).collect();
    let more = if towns.len() > 12 {
        format!(" 等 {} 處", towns.len())
    } else {
        String::new()
    };
    format!(
        "{}｜{}：{}{more}",
        counts.join(" "),
        label(top),
        names.join("、")
    )
}

fn report(r: &Report, update: bool) -> String {
    let kind = if update { "（修正）" } else { "" };
    format!(
        "地震報告{kind} {}｜{} ({}, {})｜M{} 深 {} km｜最大 {}｜發震 {}",
        r.id,
        r.loc,
        r.lat,
        r.lon,
        r.mag,
        r.depth,
        level::label(r.int),
        when(r.time)
    )
}

pub fn on_event(e: &mut Engine, event: &Event) {
    let mode = match e.mode {
        Mode::Live => "",
        Mode::Report => "〔報告重播〕",
        Mode::File => "〔檔案重播〕",
    };
    macro_rules! say {
        ($level:ident, $($text:tt)+) => { log::$level!(target: "event", $($text)+) };
    }
    match event {
        Event::MainWindowHidden(true) => say!(info, "主視窗隱藏"),
        Event::MainWindowHidden(false) => say!(info, "主視窗顯示"),
        Event::Offline(offline) => match (offline, e.journal.had_data) {
            // Up from the start until the first frame: not a drop.
            (true, false) => say!(info, "等待第一筆即時資料"),
            (false, false) => {
                e.journal.had_data = true;
                say!(info, "收到第一筆即時資料");
            }
            (true, true) => say!(warn, "超過時限沒有收到即時資料，顯示斷線警告"),
            (false, true) => say!(info, "即時資料恢復，斷線警告解除"),
        },
        Event::UpdateReady(label) => say!(info, "更新 {label} 已下載，等重新啟動套用"),
        Event::Rts => e.journal_rts(),
        Event::ModeReset => say!(info, "即時／重播切換，清除所有事件狀態"),

        Event::EewRelease(x) => say!(info, "{mode}{}", eew("發布", x)),
        Event::EewUpdate(x) => say!(info, "{mode}{}", eew("更新", x)),
        Event::EewAlert(x) => say!(warn, "{mode}{}", eew("升級為警報", x)),
        Event::EewCancel(x) => say!(warn, "{mode}{}", eew("取消", x)),
        Event::EewEnd(x) => say!(info, "{mode}{}", eew("結束", x)),
        Event::NewAreaAlert(cities) => {
            say!(warn, "{mode}預警新增警報區域：{}", cities.join("、"));
        }

        Event::IntensityRelease(r) | Event::IntensityUpdate(r) => {
            let kind = match event {
                Event::IntensityRelease(_) => "發布",
                _ => "更新",
            };
            let max = level::label(r.max.into());
            say!(
                info,
                "{mode}震度速報 {kind} {}｜最大 {max}｜{}",
                r.id,
                areas(&r.area)
            );
        }
        Event::IntensityEnd(r) => say!(info, "{mode}震度速報 結束 {}", r.id),
        Event::LpgmRelease(r) => {
            let max = r.list.iter().map(|s| s.lpgm).max().unwrap_or(0);
            let count = r.list.len();
            say!(
                info,
                "{mode}長週期地震動 {}｜{count} 站｜最大階級 {max}",
                r.id
            );
        }

        Event::ReportRelease { report: r, update } => say!(info, "{mode}{}", report(r, *update)),
        Event::ReportSpeechEnd(id) => say!(debug, "報告 {id} 的語音播報結束"),
        Event::Replay {
            active: true,
            report: Some(id),
        } => say!(info, "重播開始（報告 {id}）"),
        Event::Replay { active: true, .. } => say!(info, "重播開始（檔案）"),
        Event::Replay { .. } => say!(info, "重播結束，回到即時"),

        Event::RtsShindo0 => say!(info, "測站警報音：測站開始觸發"),
        Event::RtsShindo1 => say!(info, "測站警報音：測站震度 2 以上"),
        Event::RtsShindo2 => say!(warn, "測站警報音：測站震度 4 以上"),
        Event::RtsPga1 => say!(info, "測站警報音：測站加速度超過 8 gal"),
        Event::RtsPga2 => say!(warn, "測站警報音：測站加速度超過 200 gal"),
    }
}

impl Engine {
    /// Two frames a second would drown everything else: a line when the
    /// trigger changes, and one a minute to sum them up.
    fn journal_rts(&mut self) {
        let Some(rts) = self.active.rts.clone() else {
            if self.journal.trigger.take().is_some() {
                log::info!(target: "event", "RTS 清空（模式切換或資料重設）");
            }
            return;
        };
        let alerted: Vec<_> = rts.stations.iter().filter(|(_, r)| r.alert).collect();
        self.journal_trigger(&rts, alerted.clone());

        self.journal.frames += 1;
        let since = *self.journal.since.get_or_insert_with(Instant::now);
        if since.elapsed() < SUMMARY {
            return;
        }
        log::debug!(
            target: "event",
            "RTS 近 {} 秒 {} 筆｜回報測站 {}｜觸發 {}｜資料時間 {}（落後 {:.1} 秒）",
            since.elapsed().as_secs(),
            self.journal.frames,
            rts.stations.len(),
            alerted.len(),
            when(rts.time),
            (clock::now() - rts.time) as f64 / 1000.0
        );
        self.journal.frames = 0;
        self.journal.since = Some(Instant::now());
    }

    fn journal_trigger(
        &mut self,
        rts: &RtsFrame,
        mut alerted: Vec<&(String, super::types::Reading)>,
    ) {
        let boxes = rts.boxes.len();
        if boxes == 0 {
            alerted.clear();
        }
        let max_i = alerted.iter().map(|s| s.1.i).fold(-1.0, f64::max);
        let max_pga = alerted.iter().map(|s| s.1.pga).fold(0.0, f64::max);
        let now = (
            alerted.len(),
            max_i.round() as i64,
            max_pga.round() as i64,
            boxes,
        );
        let before = self.journal.trigger.replace(now);
        if before == Some(now) {
            return;
        }
        if alerted.is_empty() {
            if before.is_some_and(|b| b.0 != 0) {
                log::info!(target: "event", "RTS 觸發結束，沒有測站在警戒中");
            }
            return;
        }
        alerted.sort_by(|(_, a), (_, b)| b.i.total_cmp(&a.i).then(b.pga.total_cmp(&a.pga)));
        let top: Vec<String> = alerted
            .iter()
            .take(5)
            .map(|(id, r)| {
                let at = self.stations.get(id).and_then(|s| s.at());
                let place = at.map_or_else(|| "?".into(), |at| place(at.code));
                format!("{id} {place} 震度 {:.1} PGA {:.1}", r.i, r.pga)
            })
            .collect();
        log::info!(
            target: "event",
            "RTS 觸發 {} 站｜最大震度 {max_i:.1}｜最大 PGA {max_pga:.1} gal｜警戒框 {boxes} 區｜{}",
            alerted.len(),
            top.join("；")
        );
    }
}
