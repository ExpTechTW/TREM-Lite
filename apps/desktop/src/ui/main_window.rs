//! The main window: the map all over it, the headline across the top, the
//! intensity ruler down the left, the reports down the right, and a bar along
//! the bottom with the clock, the connections and the buttons.

use egui::{pos2, vec2, Color32, CursorIcon, Id, Painter, Rect, Sense, Ui};

use super::{
    ease, face, focus_ring, hands::hands, headline, icon, icons, rect, reports, rgb, ruler, text,
    text_width, word_button, At, Scroll,
};
use super::{BAR, INK, MUTED, PANEL, RAISED, TROUBLE};
use crate::core::live::{self, Light};
use crate::core::text::{date, exact_clock, place};
use crate::core::types::Report;
use crate::core::view::{Panel, Scale, View};
use crate::core::{clock as time, locked};
use crate::map::Map;

/// What a button was pressed for.
pub enum Act {
    Settings,
    Locate,
    /// Restart to install the downloaded update.
    Update,
    OpenReport(Report),
    Replay(Report),
    StopReplay,
}

const BAR_HEIGHT: f32 = 46.0;

pub struct MainWindow {
    /// Whether the reports are out; `None` until the window's width is known.
    open: Option<bool>,
    scroll: Scroll,
    version: String,
}

impl MainWindow {
    pub fn new() -> Self {
        Self {
            open: None,
            scroll: Scroll::default(),
            version: crate::version::label(env!("CARGO_PKG_VERSION")),
        }
    }

    pub fn show(&mut self, ui: &mut Ui, view: &View, map: Option<&mut Map>) -> Vec<Act> {
        let all = ui.max_rect();
        let panel = &view.panel;
        // The reports start put away where they would cover most of the map.
        let open = *self.open.get_or_insert(all.width() >= 1080.0);
        match map {
            Some(map) => {
                map.camera.covered = covered(open, view);
                hands(ui, all, map);
            }
            None => {
                let (x, y) = (all.center().x, all.center().y);
                let words = "這台電腦無法顯示地圖，警報與音效仍會運作";
                text(
                    ui.painter(),
                    At::Center,
                    x,
                    y,
                    words,
                    face(15.0, 500.0, MUTED),
                );
            }
        }
        let mut acts = Vec::new();

        let id = Id::unique("reports-out");
        let ctx = ui.ctx().clone();
        let out = ctx.animate_bool_with_time_and_easing(id, open, 0.22, ease);
        let floor = all.bottom() - BAR_HEIGHT;
        let edge = (all.right() - reports::WIDTH * out).round();

        let p = ui.painter().clone();
        let band = rect(0.0, 0.0, edge, headline::BAND);
        let below = if headline::band(&p, band, panel, 17.0) {
            let [width, height] = headline::CARD;
            headline::card(
                &p,
                rect(0.0, headline::BAND, width.min(edge), height),
                panel,
            );
            headline::BAND + 12.0
        } else {
            quiet(&p, view);
            12.0
        };
        let top = headline::BAND + headline::CARD[1] + 10.0;
        ruler::draw(&p, top, floor, view);
        let under = notices(&p, edge - 12.0, below, panel);
        let corner = pos2(edge - 12.0, floor - 12.0);
        headline::ranking(&p, corner, corner.y - under, panel);

        if out > 0.0 {
            let list = rect(edge, 0.0, reports::WIDTH, floor);
            reports::draw(ui, list, &mut self.scroll, panel, &mut acts);
        }
        self.bar(ui, all.with_min_y(floor), panel, &mut acts);
        acts
    }

    fn bar(&mut self, ui: &mut Ui, bar: Rect, panel: &Panel, acts: &mut Vec<Act>) {
        ui.interact(bar, Id::unique("bar"), Sense::CLICK | Sense::DRAG);
        ui.painter().rect_filled(bar, 0.0, BAR);
        let y = bar.center().y;

        let mut right = bar.right() - 8.0;
        let at = rect(right - 34.0, y - 17.0, 34.0, 34.0);
        if icon_button(ui, at, "設定", icons::SETTINGS) {
            acts.push(Act::Settings);
        }
        right -= 40.0;
        if locked() {
            let button = word_button(ui, right, y, "恢復自動追蹤", true);
            right = button.rect.left() - 6.0;
            let why = "地圖被移動過，不再自動移到地震的位置";
            if button.on_hover_text(why).clicked() {
                acts.push(Act::Locate);
            }
        } else {
            let at = rect(right - 34.0, y - 17.0, 34.0, 34.0);
            if icon_button(ui, at, "回到預設位置", icons::CROSSHAIR) {
                acts.push(Act::Locate);
            }
            right -= 40.0;
        }
        let open = self.open.unwrap_or(false);
        let word = if open { "收起報告" } else { "地震報告" };
        let button = word_button(ui, right, y, word, false);
        right = button.rect.left() - 14.0;
        if button.clicked() {
            self.open = Some(!open);
        }
        if let Some(update) = &panel.update {
            let word = if bar.width() < 1080.0 {
                "更新".to_string()
            } else {
                format!("安裝新版本 {update}")
            };
            let button = word_button(ui, right, y, &word, true);
            right = button.rect.left() - 14.0;
            if button
                .on_hover_text(format!("重新啟動以安裝 {update}"))
                .clicked()
            {
                acts.push(Act::Update);
            }
        } else {
            let faint = face(13.0, 500.0, MUTED);
            right = text(ui.painter(), At::Right, right, y, &self.version, faint).left() - 14.0;
        }

        let mut x = clock_face(ui, bar.left() + 14.0, y, panel);
        let replaying = panel.mode.replaying();
        if replaying {
            let word = "結束重播";
            let width = text_width(ui.painter(), word, face(14.0, 600.0, INK)) + 24.0;
            let button = word_button(ui, x + width, y, word, true);
            x = button.rect.right() + 20.0;
            if button.clicked() {
                acts.push(Act::StopReplay);
            }
        }
        for (name, light) in [("預警", Light::Eew), ("測站", Light::Rts)] {
            let trouble = match live::trouble(light) {
                None if light == Light::Rts && panel.offline => {
                    Some("超過 3 秒沒有即時測站資料".to_string())
                }
                trouble => trouble,
            };
            x = connection(ui, x, y, name, replaying, trouble);
        }
        // The least of it, where there is room.
        let faint = face(13.0, 500.0, MUTED);
        let counts = format!("觸發 {} 站　搖晃 {}", panel.triggered, panel.shake_level);
        if x + text_width(ui.painter(), &counts, faint) < right {
            text(ui.painter(), At::Left, x, y, &counts, faint);
        }
    }
}

/// How much of the map lies under what is at the window's edges.
fn covered(open: bool, view: &View) -> [f64; 4] {
    let left = f64::from(ruler::WIDTH) + 14.0;
    let top = if view.alerting() { headline::BAND } else { 0.0 };
    let right = if open { reports::WIDTH } else { 0.0 };
    [left, top.into(), right.into(), BAR_HEIGHT.into()]
}

/// With no alarm: that there is none, if that can be known, and what the map
/// shows instead.
fn quiet(p: &Painter, view: &View) {
    let map = &view.map;
    let shows = match (&map.overlay, &map.report) {
        (Some(overlay), _) if overlay.scale == Scale::Lpgm => "地圖：長週期地震動階級".into(),
        (Some(_), _) => "地圖：震度速報".into(),
        (None, Some(report)) => format!("地圖：{}的地震報告", place(&report.loc)),
        (None, None) => "地圖：即時測站".to_string(),
    };
    let state = if view.panel.offline {
        "目前收不到地震預警"
    } else {
        "沒有生效中的地震預警"
    };
    let shadow = Color32::from_black_alpha(140);
    for (y, words, look) in [
        (22.0, state, face(15.0, 700.0, INK)),
        (43.0, shows.as_str(), face(13.0, 500.0, MUTED)),
    ] {
        text(p, At::Left, 15.0, y + 1.0, words, look.color(shadow));
        text(p, At::Left, 14.0, y, words, look);
    }
}

fn icon_button(ui: &mut Ui, at: Rect, name: &str, picture: icons::Icon) -> bool {
    let button = ui.interact(at, Id::unique(("icon", name)), Sense::click());
    let p = ui.painter();
    if button.hovered() {
        p.rect_filled(at, 6, RAISED);
    }
    icon(p, at.shrink(7.0), picture, INK);
    if button.has_focus() {
        focus_ring(p, at, 6);
    }
    let button = button.on_hover_cursor(CursorIcon::PointingHand);
    button.on_hover_text(name).clicked()
}

/// The time large, the date after it. Cut off from the server it stops at the
/// last data. Where it ends.
fn clock_face(ui: &mut Ui, x: f32, y: f32, panel: &Panel) -> f32 {
    let stopped = panel.offline && panel.last_data > 0;
    let now = if stopped {
        panel.last_data
    } else {
        time::now()
    };
    let color = if panel.offline { TROUBLE } else { INK };
    let p = ui.painter();
    let hour = text(
        p,
        At::Left,
        x,
        y,
        &exact_clock(now),
        face(23.0, 700.0, color),
    );
    let color = if panel.offline { TROUBLE } else { MUTED };
    let small = face(13.0, 500.0, color);
    let date = text(p, At::Left, hour.right() + 10.0, y + 3.0, &date(now), small);
    if stopped {
        let at = hour.union(date);
        let clock = ui.interact(at, Id::unique("clock"), Sense::hover());
        clock.on_hover_text("最後一次收到資料的時間");
    }
    date.right() + 22.0
}

/// One stream: a dot when it works, a ring while a replay has it wait, and the
/// word itself in red when it does not.
fn connection(
    ui: &mut Ui,
    x: f32,
    y: f32,
    name: &str,
    replaying: bool,
    trouble: Option<String>,
) -> f32 {
    let p = ui.painter();
    let dot = pos2(x + 4.0, y + 0.5);
    let (color, words, state) = if replaying {
        p.circle_stroke(dot, 3.0, egui::Stroke::new(1.5, MUTED));
        (MUTED, name.to_string(), "重播中，即時連線暫停".to_string())
    } else if let Some(why) = trouble {
        p.circle_filled(dot, 4.0, TROUBLE);
        (TROUBLE, format!("{name}中斷"), why)
    } else {
        p.circle_filled(dot, 3.5, INK);
        (MUTED, name.to_string(), "連線正常".to_string())
    };
    let written = text(p, At::Left, x + 14.0, y, &words, face(13.0, 600.0, color));
    let at = Rect::from_min_max(pos2(x, y - 12.0), pos2(written.right(), y + 12.0));
    let light = ui.interact(at, Id::unique(("light", name)), Sense::hover());
    light.on_hover_text(state);
    written.right() + 18.0
}

/// What keeps the readings from being trusted, down from `y`; where it ends.
fn notices(p: &Painter, right: f32, mut y: f32, panel: &Panel) -> f32 {
    let mut notice = |picture, title: &str, words: &str, fill: Color32| {
        let title_face = face(15.0, 700.0, INK);
        let words_face = face(13.0, 500.0, INK);
        let width = text_width(p, title, title_face).max(text_width(p, words, words_face));
        let at = rect(right - width - 60.0, y, width + 60.0, 56.0);
        p.rect_filled(at, 0.0, fill);
        icon(
            p,
            Rect::from_center_size(at.left_center() + vec2(24.0, 0.0), vec2(22.0, 22.0)),
            picture,
            INK,
        );
        text(p, At::Left, at.left() + 46.0, y + 18.5, title, title_face);
        text(p, At::Left, at.left() + 46.0, y + 39.0, words, words_face);
        y += 64.0;
    };
    if panel.offline {
        let words = "收不到地震警報，連線恢復後自動更新";
        notice(icons::WIFI_OFF, "連線中斷", words, rgb(0x9e1c1c));
    }
    if panel.unstable {
        let words = "受地震活動影響，測站數值可能不準";
        notice(icons::ALERT_TRIANGLE, "觀測不穩定", words, PANEL);
    }
    y
}
