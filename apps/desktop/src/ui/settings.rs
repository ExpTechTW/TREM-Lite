//! The settings window: the frame around four pages, each only what is used.
//! Every change is saved at once.

use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::{pos2, vec2, CursorIcon, Id, Order, Rect, Sense, Ui};

use serde::{Deserialize, Serialize};

use super::controls::Page;
use super::icons::{self, Icon};
use super::station_menu::{Picked, StationMenu};
use super::stations::{by_place, listed_under, CityStations};
use super::{css, ease, face, focus_ring, icon, rect, text, At, Scroll};
use super::{BAR, GROUND, INK, LINE, OVER_DRAG, RAISED};
use crate::config::{Config, IdleMap};
use crate::core::types::Stations;

pub const SIZE: [f64; 2] = [970.0, 590.0];

const REPO: &str = "https://github.com/ExpTechTW/TREM-Lite";
const CONTRIBUTORS: &str = "https://github.com/ExpTechTW/TREM-Lite/graphs/contributors";
const SIDEBAR: f32 = 180.0;
const HEADER: f32 = 66.0;
/// A message goes after this long.
const MESSAGE: Duration = Duration::from_millis(3_500);

/// What the window asks for.
pub enum Act {
    Save(Config),
    Reset,
    /// Start with the system, or not. Kept in the config once it is done.
    Autostart(bool),
    /// Play a sound effect once.
    Preview(&'static str),
    CheckUpdate,
    OpenLogs,
    OpenUrl(&'static str),
    Drag,
    Minimize,
    Close,
}

/// The pages. Kept by name, for the next time the window opens.
#[derive(Clone, Copy, PartialEq, Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Tab {
    General,
    Alerts,
    Sound,
    About,
}

const TABS: [(Tab, &str, Icon); 4] = [
    (Tab::General, "一般", icons::SLIDERS_HORIZONTAL),
    (Tab::Alerts, "警報", icons::BELL_RING),
    (Tab::Sound, "音效", icons::VOLUME2),
    (Tab::About, "關於", icons::INFO),
];

/// Which events bring the window forward.
const WINDOW_EVENTS: [(&str, &str); 4] = [
    ("show-window-eew", "地震預警"),
    ("show-window-detect", "地震檢知"),
    ("show-window-rts-intensity", "震度速報"),
    ("show-window-report", "地震報告"),
];

struct Sound {
    key: &'static str,
    name: &'static str,
    when: &'static str,
    clip: &'static str,
}

const fn sound(
    key: &'static str,
    name: &'static str,
    when: &'static str,
    clip: &'static str,
) -> Sound {
    Sound {
        key,
        name,
        when,
        clip,
    }
}

/// The sound effects by group.
const SOUNDS: [(&str, &[Sound]); 3] = [
    (
        "地震預警",
        &[
            sound("sound-effects-EEW", "地震預警", "收到地震預警時", "EEW"),
            sound(
                "sound-effects-EEW2",
                "緊急地震速報",
                "預警升級為警報時",
                "ALERT",
            ),
            sound(
                "sound-effects-Update",
                "預警更新",
                "預警內容更新時",
                "UPDATE",
            ),
        ],
    ),
    (
        "地震檢知",
        &[
            sound(
                "sound-effects-Shindo0",
                "檢知・弱",
                "測站偵測到搖晃",
                "SHINDO0",
            ),
            sound(
                "sound-effects-Shindo1",
                "檢知・中",
                "測站震度 2 以上",
                "SHINDO1",
            ),
            sound(
                "sound-effects-Shindo2",
                "檢知・強",
                "測站震度 4 以上",
                "SHINDO2",
            ),
            sound(
                "sound-effects-PGA1",
                "加速度・中",
                "測站加速度超過 8 gal",
                "PGA1",
            ),
            sound(
                "sound-effects-PGA2",
                "加速度・強",
                "測站加速度超過 200 gal",
                "PGA2",
            ),
        ],
    ),
    (
        "報告",
        &[
            sound(
                "sound-effects-PAlert",
                "震度速報",
                "收到震度速報或長週期地震動時",
                "INTENSITY",
            ),
            sound(
                "sound-effects-Report",
                "地震報告",
                "收到地震報告時",
                "REPORT",
            ),
        ],
    ),
];

const IDLE_MAPS: [(IdleMap, &str); 2] = [(IdleMap::Report, "地震報告"), (IdleMap::Rts, "即時測站")];

pub struct Settings {
    pub tab: Tab,
    config: Arc<Config>,
    stations: Arc<Stations>,
    tree: Vec<CityStations>,
    scroll: Scroll,
    /// How tall the page was when last painted.
    content: f32,
    menu: Option<StationMenu>,
    confirm_reset: bool,
    message: Option<(String, Instant)>,
    version: String,
    system: String,
}

impl Settings {
    pub fn new(tab: Tab, config: Arc<Config>) -> Self {
        let version = crate::version::label(env!("CARGO_PKG_VERSION"));
        Self {
            tab,
            config,
            stations: Arc::default(),
            tree: Vec::new(),
            scroll: Scroll::default(),
            content: 0.0,
            menu: None,
            confirm_reset: false,
            message: None,
            version,
            system: crate::version::system(),
        }
    }

    /// The settings as they now are, wherever they were changed.
    pub fn set_config(&mut self, config: Arc<Config>) {
        if Arc::ptr_eq(&self.config, &config) {
            return;
        }
        self.config = config;
        self.tree = by_place(&self.stations, &self.config.station());
    }

    pub fn set_stations(&mut self, stations: Arc<Stations>) {
        self.stations = stations;
        self.tree = by_place(&self.stations, &self.config.station());
    }

    /// A message at the bottom, for a few seconds.
    pub fn say(&mut self, message: impl Into<String>) {
        self.message = Some((message.into(), Instant::now()));
    }

    pub fn show(&mut self, ui: &mut Ui) -> Vec<Act> {
        let all = ui.max_rect();
        let mut acts = Vec::new();
        self.sidebar(ui, all, &mut acts);
        self.header(ui, all, &mut acts);

        let view = Rect::from_min_max(pos2(SIDEBAR, HEADER), all.max);
        let inside = ui.rect_contains_pointer(view) && self.menu.is_none();
        self.scroll.wheel(ui, view, self.content, inside);
        let clip = ui.clip_rect();
        let top = view.top() - self.scroll.at;
        let mut page = Page::new(ui, view, top);
        match self.tab {
            Tab::General => self.general(&mut page, all, &mut acts),
            Tab::Alerts => self.alerts(&mut page, &mut acts),
            Tab::Sound => self.sounds(&mut page, &mut acts),
            Tab::About => self.about(&mut page, &mut acts),
        }
        self.content = page.y - top + 32.0;
        let focused = page.focused;
        ui.set_clip_rect(clip);
        if let Some(item) = focused {
            let above = view.top() - self.scroll.at;
            let item = egui::Rangef::new(item.min - above, item.max - above);
            self.scroll.reveal(view, item);
        }
        self.scroll
            .bar(ui, Id::unique("page"), view, self.content, inside);
        self.toast(ui, all);
        // It opens over the main window, which is as dark, without a frame.
        let edge = egui::Stroke::new(1.0, LINE);
        let p = ui.painter();
        p.rect_stroke(all, 0.0, edge, egui::StrokeKind::Inside);
        acts
    }

    fn sidebar(&mut self, ui: &mut Ui, all: Rect, acts: &mut Vec<Act>) {
        let side = all.with_max_x(SIDEBAR);
        if ui
            .interact(side, Id::unique("side"), Sense::DRAG)
            .drag_started()
        {
            acts.push(Act::Drag);
        }
        let p = ui.painter().clone();
        p.rect_filled(all, 0.0, GROUND);
        p.rect_filled(side, 0.0, BAR);
        text(&p, At::Left, 22.0, 34.0, "設定", face(22.0, 800.0, INK));

        for (n, (tab, name, picture)) in TABS.into_iter().enumerate() {
            let at = rect(10.0, 66.0 + n as f32 * 42.0, SIDEBAR - 20.0, 38.0);
            let button = ui.interact(at, Id::unique(("tab", n)), OVER_DRAG);
            let (fill, ink) = match (tab == self.tab, button.hovered()) {
                (true, _) => (INK, GROUND),
                (_, true) => (RAISED, INK),
                _ => (BAR, INK),
            };
            p.rect_filled(at, 6, fill);
            let y = at.center().y;
            icon(&p, rect(22.0, y - 8.5, 17.0, 17.0), picture, ink);
            text(&p, At::Left, 50.0, y, name, face(15.0, 600.0, ink));
            if button.has_focus() {
                focus_ring(&p, at.shrink(3.0), 4);
            }
            if button.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                self.tab = tab;
                self.scroll = Scroll::default();
                self.menu = None;
                // Any press on a tab, the open one included, takes the
                // question back.
                self.confirm_reset = false;
            }
        }
    }

    fn header(&mut self, ui: &mut Ui, all: Rect, acts: &mut Vec<Act>) {
        let bar = Rect::from_min_max(pos2(SIDEBAR, 0.0), pos2(all.right(), HEADER));
        if ui
            .interact(bar, Id::unique("bar"), Sense::DRAG)
            .drag_started()
        {
            acts.push(Act::Drag);
        }
        let name = TABS.iter().find(|t| t.0 == self.tab).map_or("", |t| t.1);
        let p = ui.painter().clone();
        text(
            &p,
            At::Left,
            SIDEBAR + 32.0,
            34.0,
            name,
            face(22.0, 800.0, INK),
        );
        let buttons = [
            (86.0, icons::MINUS, "最小化", Act::Minimize),
            (48.0, icons::X, "關閉", Act::Close),
        ];
        for (from_right, picture, name, act) in buttons {
            let at = rect(all.right() - from_right, 17.0, 34.0, 34.0);
            let button = ui.interact(at, Id::unique(name), OVER_DRAG);
            if button.hovered() {
                p.rect_filled(at, 6, RAISED);
            }
            icon(&p, at.shrink(8.0), picture, INK);
            if button.has_focus() {
                focus_ring(&p, at, 6);
            }
            if button.on_hover_cursor(CursorIcon::PointingHand).clicked() {
                acts.push(act);
            }
        }
    }

    fn toast(&mut self, ui: &mut Ui, all: Rect) {
        self.message = self.message.take().filter(|m| m.1.elapsed() < MESSAGE);
        let Some((message, since)) = &self.message else {
            return;
        };
        ui.ctx()
            .request_repaint_after(MESSAGE.saturating_sub(since.elapsed()));
        let layer = egui::LayerId::new(Order::Foreground, Id::unique("message"));
        let p = ui.ctx().layer_painter(layer);
        let words = face(14.0, 600.0, GROUND);
        let most = all.width() - SIDEBAR - 70.0;
        let width = super::text_width(&p, message, words).min(most);
        let size = vec2(width + 30.0, 41.5);
        let at = Rect::from_min_size(all.max - vec2(20.0, 20.0) - size, size);
        let shadow = egui::Shadow {
            offset: [0, 8],
            blur: 24,
            spread: 0,
            color: css(0x00000066),
        };
        p.add(shadow.as_shape(at, 6));
        p.rect_filled(at, 6, INK);
        super::text_within(&p, at.left() + 15.0, at.center().y, most, message, words);
    }

    /// A switch of the config's, under its own key.
    fn switch(
        &self,
        page: &mut Page,
        acts: &mut Vec<Act>,
        key: &str,
        name: &str,
        hint: Option<&str>,
    ) {
        if let Some(on) = page.toggle(name, hint, self.config.on(key)) {
            self.set(acts, |c| c.set_switch(key, on));
        }
    }

    fn set(&self, acts: &mut Vec<Act>, change: impl FnOnce(&mut Config)) {
        let mut next = Config::clone(&self.config);
        change(&mut next);
        acts.push(Act::Save(next));
    }

    // ─── 一般 ───────────────────────────────────────────────────────────────

    fn general(&mut self, page: &mut Page, window: Rect, acts: &mut Vec<Act>) {
        let note = "主畫面顯示這個測站的即時震度與加速度。";
        page.group("我的測站", Some(note), |page| {
            self.station(page, window, acts)
        });

        page.group("地圖", None, |page| {
            self.idle_map(page, acts);
            // Stored the other way round: the config says when not to zoom.
            let key = "graphics-block-auto-zoom";
            let hint = "有地震預警、檢知或報告時，地圖自動移到相關區域";
            let zooms = !self.config.on(key);
            if let Some(on) = page.toggle("自動縮放到事件", Some(hint), zooms) {
                self.set(acts, |c| c.set_switch(key, !on));
            }
        });

        page.group("系統", None, |page| {
            let on = self.config.on("other-auto-start");
            let hint = "登入電腦後自動啟動 TREM Lite";
            if let Some(on) = page.toggle("開機時自動啟動", Some(hint), on) {
                acts.push(Act::Autostart(on));
            }
            let ctx = page.ui.ctx().clone();
            let id = Id::unique("autostart");
            let t = ctx.animate_bool_with_time_and_easing(id, on, 0.22, ease);
            page.dependent(t, |page| {
                let hint = "關閉時在背景啟動，可從系統匣開啟主視窗；不影響手動啟動";
                let name = "開機啟動時顯示主視窗";
                self.switch(page, acts, "autostart-show-window", name, Some(hint));
            });
        });
    }

    fn station(&mut self, page: &mut Page, window: Rect, acts: &mut Vec<Act>) {
        if self.tree.is_empty() {
            page.row("測站清單載入中，請稍後再開啟設定", None, [0.0, 0.0]);
            return;
        }
        let value = self.config.station();
        let path = match listed_under(&self.tree, &value) {
            Some((c, t)) => {
                let (city, town) = (&self.tree[c], &self.tree[c].towns[t]);
                let mut path = vec![city.city, town.town];
                if town.ids.len() > 1 {
                    path.push(&value);
                }
                path.join(" › ")
            }
            None => "選擇測站".into(),
        };
        let row = page.row("測站", None, [0.0, 34.0]);
        let width = (page.text_width(&path) + 45.0).min(row.at.width() - 90.0);
        let field = page.field(row, width, &path, self.menu.is_some());
        if field.clicked() {
            self.menu = match self.menu {
                None => Some(StationMenu::new(&self.tree, &value)),
                Some(_) => None,
            };
        }
        let Some(menu) = &mut self.menu else { return };
        match menu.show(page.ui, window, field.rect, &self.tree, &value) {
            Some(Picked::Station(id)) => {
                self.menu = None;
                self.set(acts, |c| c.set_station(&id));
            }
            Some(Picked::Nothing) => self.menu = None,
            None => {}
        }
    }

    fn idle_map(&self, page: &mut Page, acts: &mut Vec<Act>) {
        let hint = "沒有地震預警、檢知或震度速報時，地圖上預設看到的內容";
        let row = page.row("無地震時顯示", Some(hint), [230.0, 32.0]);
        let idle = self.config.idle_map();
        let chosen = IDLE_MAPS.iter().position(|m| m.0 == idle).unwrap_or(0);
        if let Some(n) = page.choice(row, &IDLE_MAPS.map(|m| m.1), chosen) {
            self.set(acts, |c| c.set_idle_map(IDLE_MAPS[n].0));
        }
    }

    // ─── 警報 ───────────────────────────────────────────────────────────────

    fn alerts(&self, page: &mut Page, acts: &mut Vec<Act>) {
        let note = "主視窗縮小或隱藏時，發生以下事件會把它叫回前景。";
        page.group("跳出主視窗", Some(note), |page| {
            for (key, name) in WINDOW_EVENTS {
                self.switch(page, acts, key, name, None);
            }
        });
        let note = "主視窗縮小或隱藏，而且正在地震預警或檢知時，用置頂小視窗顯示。預設開著。";
        page.group("子母畫面", Some(note), |page| {
            let hint = "關掉之後不再跳出這個小視窗。若上面的跳出主視窗有開，會改把主視窗叫回前景";
            self.switch(page, acts, "show-pip", "顯示子母畫面", Some(hint));
        });
        page.group("語音", None, |page| {
            let hint = "朗讀地震預警、震度速報與地震報告的內容";
            self.switch(page, acts, "other-tts", "語音播報", Some(hint));
        });
    }

    // ─── 音效 ───────────────────────────────────────────────────────────────

    fn sounds(&self, page: &mut Page, acts: &mut Vec<Act>) {
        for (group, sounds) in SOUNDS {
            page.group(group, None, |page| {
                for sound in sounds {
                    let on = self.config.on(sound.key);
                    let (switched, heard) = page.sound(sound.name, sound.when, on);
                    if let Some(on) = switched {
                        self.set(acts, |c| c.set_switch(sound.key, on));
                    }
                    if heard {
                        acts.push(Act::Preview(sound.clip));
                    }
                }
            });
        }
    }

    // ─── 關於 ───────────────────────────────────────────────────────────────

    fn about(&mut self, page: &mut Page, acts: &mut Vec<Act>) {
        let note = "新版本會在背景自動下載。";
        let mut copied = false;
        page.group("版本", Some(note), |page| {
            let row = page.row("TREM Lite", None, [82.0, 32.0]);
            if page.button(row, row.right, "檢查更新", None) {
                acts.push(Act::CheckUpdate);
            }
            page.value(row, row.right - 96.0, &self.version);
            let name = "自動重新啟動以完成更新";
            let hint = "新版本下載後，在沒有地震事件時自動重新啟動並套用；關閉則等下次開啟時套用";
            self.switch(page, acts, "update-auto-restart", name, Some(hint));
            let name = "更新完成後自動開啟主視窗";
            let hint = "重新啟動套用更新後把主視窗叫回前景；開機時在背景啟動或原本縮在系統匣的電腦，更新完也會打開，直播擷取才不會中斷";
            self.switch(page, acts, "update-show-window", name, Some(hint));
            let row = page.row("系統", None, [0.0, 22.0]);
            page.value(row, row.right, &self.system);
            let row = page.row("回報問題時附上版本與系統", None, [84.0, 32.0]);
            copied = page.button(row, row.right, "複製", Some(icons::COPY));
            let row = page.row("日誌（最近 7 天，每小時一份）", None, [126.0, 32.0]);
            if page.button(row, row.right, "開啟資料夾", Some(icons::FOLDER_OPEN)) {
                acts.push(Act::OpenLogs);
            }
        });
        if copied {
            let info = format!("TREM Lite {}\n{}", self.version, self.system);
            page.ui.ctx().copy_text(info);
            self.say("已複製版本資訊");
        }
        page.group("資料來源", None, |page| {
            let sources = [
                ("地震預警、地震報告", "交通部中央氣象署"),
                ("即時測站、震度速報", "ExpTech Studio（TREM 測站網）"),
            ];
            for (name, source) in sources {
                let row = page.row(name, None, [0.0, 22.0]);
                page.value(row, row.right, source);
            }
        });
        page.group("連結", None, |page| {
            let row = page.row("原始碼與問題回報", None, [0.0, 22.0]);
            if page.link(row, "GitHub") {
                acts.push(Act::OpenUrl(REPO));
            }
            let row = page.row("貢獻者", None, [0.0, 22.0]);
            if page.link(row, "查看") {
                acts.push(Act::OpenUrl(CONTRIBUTORS));
            }
        });
        page.group("還原", None, |page| {
            let row = page.row("將所有設定還原為預設值", None, [82.0, 32.0]);
            if !self.confirm_reset {
                self.confirm_reset = page.danger_button(row, row.right, "還原預設");
                return;
            }
            // Asked once more before it is done.
            let sure = page.danger_button(row, row.right, "確定還原");
            let left = row.right - page.button_width("確定還原", None) - 12.0;
            let cancelled = page.button(row, left, "取消", None);
            if sure {
                acts.push(Act::Reset);
            }
            self.confirm_reset = !sure && !cancelled;
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui::click;

    fn clicked(x: f32, y: f32) -> (Vec<Act>, Vec<Act>, Tab) {
        let mut settings = Settings::new(Tab::General, Arc::default());
        let (pressed, released) = click(SIZE, pos2(x, y), |ui| settings.show(ui));
        (pressed, released, settings.tab)
    }

    /// A window that the system moves never hears that the pointer was let go.
    #[test]
    fn a_button_in_the_title_bar_does_not_drag_the_window() {
        let right = SIZE[0] as f32;
        let (pressed, released, _) = clicked(right - 31.0, 34.0);
        assert!(pressed.is_empty());
        assert!(matches!(released[..], [Act::Close]));
        let (pressed, released, _) = clicked(right - 69.0, 34.0);
        assert!(pressed.is_empty());
        assert!(matches!(released[..], [Act::Minimize]));
    }

    #[test]
    fn a_page_opens_without_dragging_the_window() {
        let (pressed, released, tab) = clicked(60.0, 127.0);
        assert!(pressed.is_empty() && released.is_empty());
        assert_eq!(tab, Tab::Alerts);
    }

    #[test]
    fn the_rest_of_the_frame_drags_the_window() {
        for (x, y) in [(500.0, 34.0), (60.0, 400.0)] {
            let (pressed, released, _) = clicked(x, y);
            assert!(matches!(pressed[..], [Act::Drag]));
            assert!(released.is_empty());
        }
    }
}
