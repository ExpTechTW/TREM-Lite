//! Desktop notifications.

use super::event::Event;
use super::types::{Eew, Intensity, Lpgm, Report};
use super::{geo, level, text, Effect, Engine};

/// The highest county of a report.
fn strongest_county(report: &Report) -> (i64, &str) {
    let mut most = (0, "");
    for (name, county) in &report.list.0 {
        if county.int > most.0 {
            most = (county.int, name);
        }
    }
    most
}

impl Engine {
    fn notify(&mut self, title: String, body: String) {
        log::info!(target: "notify", "系統通知：{title}｜{}", body.replace('\n', " "));
        self.effect(Effect::Notify { title, body });
    }

    pub(super) fn notices_on(&mut self, event: &Event) {
        let station = |title: &str| (title.to_string(), "請注意今後的資訊。".to_string());
        let (title, body) = match event {
            Event::EewRelease(eew) | Event::EewUpdate(eew) => eew_notice(eew),
            Event::EewCancel(eew) => (
                format!("⚠️ 地震速報 {}報（取消）", eew.serial),
                format!("{} 最大預估不明\n{}", text::clock(eew.eq.time), eew.eq.loc),
            ),
            Event::RtsShindo2 => station("🟥 強震檢測"),
            Event::RtsShindo1 => station("🟧 震動檢測"),
            Event::RtsShindo0 => station("🟩 弱反應"),
            Event::ReportRelease { report, update } => report_notice(report, *update),
            Event::IntensityRelease(report) | Event::IntensityUpdate(report) => {
                if self.surveyed() >= report.max {
                    return;
                }
                intensity_notice(report)
            }
            Event::LpgmRelease(report) => self.lpgm_notice(report),
            _ => return,
        };
        self.notify(title, body);
    }

    /// The highest level of the shake report already up.
    pub(super) fn surveyed(&self) -> u8 {
        self.view.panel.survey.map_or(0, |(_, max)| max)
    }

    /// The city and town of a station of the older network, which the
    /// long-period reports name.
    pub(super) fn legacy_place(&self, id: &str) -> Option<geo::Place> {
        geo::town_of(self.legacy_stations.get(id)?.at()?.code)
    }

    fn lpgm_notice(&self, report: &Lpgm) -> (String, String) {
        let (mut max, mut city) = (0, "");
        for station in &report.list {
            if station.lpgm > max {
                max = station.lpgm;
                city = self.legacy_place(&station.id).map_or(city, |p| p.city);
            }
        }
        (
            "🔔 長週期地震動".into(),
            format!("{city}觀測到最大長週期地震動階級{max}。"),
        )
    }
}

fn eew_notice(eew: &Eew) -> (String, String) {
    let kind = if eew.alert() {
        "🚨 緊急地震速報"
    } else {
        "⚠️ 地震速報"
    };
    let eq = &eew.eq;
    let time = text::clock(eq.time);
    let max = level::name(eq.max);
    (
        format!("{kind} {}報", eew.serial),
        format!(
            "{time} 最大預估 {max}\n{} M{} {}km",
            eq.loc, eq.mag, eq.depth
        ),
    )
}

fn report_notice(report: &Report, update: bool) -> (String, String) {
    let (max, county) = strongest_county(report);
    let kind = if update {
        "地震報告更新"
    } else {
        "地震報告"
    };
    let label = if report.numbered() {
        report.number()
    } else {
        "小區域有感地震"
    };
    (
        format!("🔔 {kind} [{label}]"),
        format!(
            "{} {} M{:.1}，{county}最大震度{}。",
            text::clock(report.time),
            report.loc,
            report.mag,
            level::name(max)
        ),
    )
}

fn intensity_notice(report: &Intensity) -> (String, String) {
    let (&max, towns) = report
        .area
        .last_key_value()
        .unwrap_or((&0, const { &Vec::new() }));
    (
        format!("📨 震度速報 [{}]", text::clock(report.id)),
        format!(
            "震度{} {}",
            level::name(max.into()),
            geo::cities_of(towns).join("、")
        ),
    )
}
