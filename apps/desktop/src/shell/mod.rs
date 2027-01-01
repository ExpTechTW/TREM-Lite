//! The windows, on the main thread: which are open, what they show, and what
//! is done about what is pressed in them. Everything they show comes from the
//! engine (src/core), which goes on without them.
//!
//! A window is drawn when something in it changed, when the map moves, and by
//! the clock; not at all while nobody can see it.

mod tray;
mod window;

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use glutin::config::Config as GlConfig;
use tray_icon::TrayIcon;
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalPosition, LogicalSize, PhysicalPosition};
use winit::event::WindowEvent;
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::window::{
    Icon, Theme, UserAttentionType, Window, WindowAttributes, WindowId, WindowLevel,
};

use crate::audio::AudioEngine;
use crate::core::types::Stations;
use crate::core::view::View;
use crate::core::{self, clock, Effect, Handle};
use crate::map::{Map, Moment};
use crate::ui::main_window::{self, MainWindow};
use crate::ui::settings::{self, Settings, Tab};
use crate::ui::{pip, GROUND};
use crate::updater::{self, markers, Found};
use crate::{autostart, config, launch, logging, rt, version};
use window::GlWindow;

const MAIN_SIZE: LogicalSize<f64> = LogicalSize::new(1280.0, 815.0);
const MAIN_LEAST: LogicalSize<f64> = LogicalSize::new(900.0, 680.0);

/// How often the main window is asked whether it was minimised, which no
/// system says by itself.
const LOOK: Duration = Duration::from_millis(500);
/// The map is aimed again once the window has kept its size this long.
const SETTLED: Duration = Duration::from_millis(200);

/// What wakes the windows' thread.
pub enum Wake {
    /// What the engine asks of the windows.
    Effect(Effect),
    /// The app is up: open the window, or leave it in the tray.
    Reveal {
        hidden: bool,
    },
    /// Something the map waited for has come.
    MapReady,
    /// The app was started again.
    Focus,
    Tray(tray::Act),
    /// For the settings: the stations to choose from, and what to say.
    Stations(Arc<Stations>),
    Say(String),
}

pub fn event_loop() -> Result<EventLoop<Wake>, String> {
    EventLoop::with_user_event()
        .build()
        .map_err(|e| e.to_string())
}

struct Main {
    gl: GlWindow,
    /// None where the system's OpenGL cannot draw it.
    map: Option<Map>,
    shown: bool,
    minimized: bool,
    resized: Option<Instant>,
}

impl Main {
    fn hidden(&self) -> bool {
        !self.shown || self.minimized
    }
}

pub struct App {
    proxy: EventLoopProxy<Wake>,
    engine: Handle,
    audio: Arc<AudioEngine>,
    view: Arc<View>,
    gl_config: Option<GlConfig>,
    main: Option<Main>,
    main_ui: MainWindow,
    settings: Option<(GlWindow, Settings)>,
    /// The settings' page last open.
    tab: Tab,
    pip: Option<GlWindow>,
    /// Closed by the user: it stays away until something new happens.
    pip_dismissed: bool,
    /// Whether PiP is wanted has to be asked again.
    pip_stale: bool,
    /// Asked for in the main window, opened once its frame is done.
    want_settings: bool,
    tray: Option<TrayIcon>,
    look_at: Instant,
}

impl App {
    pub fn new(proxy: EventLoopProxy<Wake>, engine: Handle, audio: Arc<AudioEngine>) -> Self {
        Self {
            proxy,
            engine,
            audio,
            view: Arc::default(),
            gl_config: None,
            main: None,
            main_ui: MainWindow::new(),
            settings: None,
            tab: core::store::load("setting-tab").unwrap_or(Tab::General),
            pip: None,
            pip_dismissed: false,
            pip_stale: false,
            want_settings: false,
            tray: None,
            look_at: Instant::now(),
        }
    }

    // ─── the main window ────────────────────────────────────────────────────

    fn main_hidden(&self) -> bool {
        self.main.as_ref().is_none_or(Main::hidden)
    }

    fn open_main(&mut self, event_loop: &ActiveEventLoop) -> Result<(), String> {
        let attributes = named(Window::default_attributes())
            .with_title("TREM Lite")
            .with_min_inner_size(MAIN_LEAST);
        let attributes = centered(event_loop, attributes, MAIN_SIZE);
        let mut gl = GlWindow::open(event_loop, attributes, &mut self.gl_config, true)?;
        let proxy = self.proxy.clone();
        let wake = move || {
            let _ = proxy.send_event(Wake::MapReady);
        };
        let map = Map::new(gl.gl.clone(), wake);
        let map = map.inspect_err(|e| log::error!(target: "map", "{e}")).ok();
        gl.soon();
        self.main = Some(Main {
            gl,
            map,
            shown: false,
            minimized: false,
            // A new map has yet to be aimed.
            resized: Some(Instant::now()),
        });
        Ok(())
    }

    /// Bring the main window to the front, open or not.
    fn focus_main(&mut self, event_loop: &ActiveEventLoop) {
        set_dock(true);
        let behind = |m: &Main| m.shown && !m.gl.window.has_focus();
        if wayland(event_loop) && self.main.as_ref().is_some_and(behind) {
            // An open window cannot come forward there, and a new one opens in
            // front: this one is made anew.
            self.main = None;
        }
        if self.main.is_none() {
            if let Err(e) = self.open_main(event_loop) {
                log::error!(target: "window", "無法開啟主視窗：{e}");
                crate::notify::show("TREM Lite 無法開啟視窗".into(), e);
                return;
            }
        }
        let Some(main) = &mut self.main else { return };
        log::debug!(
            target: "window",
            "主視窗還原、顯示並聚焦（原本{}，{}）",
            if main.shown { "顯示中" } else { "隱藏" },
            if main.minimized { "最小化" } else { "未最小化" },
        );
        let window = &main.gl.window;
        if window.is_minimized() == Some(true) {
            window.set_minimized(false);
        }
        main.shown = true;
        main.minimized = false;
        main.gl.soon();
        // Its first picture is in it before it appears.
        self.draw_main();
        if let Some(main) = &self.main {
            main.gl.window.set_visible(true);
            main.gl.window.focus_window();
        }
        self.main_changed(event_loop);
    }

    /// Close the main window to the tray: hidden, and on macOS out of the Dock.
    fn hide_main(&mut self, event_loop: &ActiveEventLoop) {
        if wayland(event_loop) {
            // It knows no hidden windows: this one is made anew.
            self.main = None;
        } else if let Some(main) = &mut self.main {
            main.gl.window.set_visible(false);
            main.shown = false;
        }
        set_dock(false);
        self.main_changed(event_loop);
    }

    /// Whether the main window can be seen may be different now.
    fn main_changed(&mut self, event_loop: &ActiveEventLoop) {
        let hidden = self.main_hidden();
        self.engine.run(move |e| e.set_main_hidden(hidden));
        self.update_pip(event_loop);
    }

    fn draw_main(&mut self) {
        let Some(main) = &mut self.main else { return };
        let (view, main_ui) = (&self.view, &mut self.main_ui);
        let Main {
            gl, map, resized, ..
        } = main;
        let covered = |map: &Option<Map>| map.as_ref().map(|m| m.camera.covered);
        let mut acts = Vec::new();
        let before = covered(map);
        let frame = gl.begin(|ui| acts = main_ui.show(ui, view, map.as_mut()));
        // Another part of the map is to be seen: like a new size.
        if covered(map) != before {
            *resized = Some(Instant::now());
        }
        let Some(frame) = frame else { return };
        let now = clock::now();
        let mut moving = false;
        match map {
            Some(map) => {
                let moment = Moment {
                    time: now,
                    flash: now.div_euclid(500) % 2 == 0,
                };
                moving = map.draw(&view.map, &moment, gl.size(), f64::from(gl.scale()));
            }
            None => gl.clear(GROUND),
        }
        gl.finish(frame);

        // The waves grow, what is triggered blinks, and the clock goes on.
        let beat = if !view.map.eews.is_empty() || !view.map.quakes.is_empty() {
            100
        } else if !view.map.boxes.is_empty() {
            500
        } else {
            1000
        };
        let wait = if moving {
            0
        } else {
            (beat - now.rem_euclid(beat)) as u64
        };
        gl.by(Instant::now() + Duration::from_millis(wait));
        self.act(acts);
    }

    fn act(&mut self, acts: Vec<main_window::Act>) {
        use main_window::Act;
        for act in acts {
            match act {
                Act::Settings => self.want_settings = true,
                Act::Locate => self.engine.run(|e| e.locate()),
                Act::Update => updater::restart(false),
                Act::OpenReport(report) => self.engine.run(move |e| e.open_report(&report)),
                Act::Replay(report) => self.engine.run(move |e| e.replay_report(&report)),
                Act::StopReplay => self.engine.run(|e| e.stop_replay()),
            }
        }
    }

    // ─── the settings ───────────────────────────────────────────────────────

    fn open_settings(&mut self, event_loop: &ActiveEventLoop) {
        if wayland(event_loop) {
            // As the main window, see `focus_main`.
            self.settings = None;
        }
        if let Some((gl, _)) = &self.settings {
            gl.window.set_minimized(false);
            gl.window.focus_window();
            return;
        }
        let size = LogicalSize::<f32>::from(settings::SIZE).cast::<f64>();
        let attributes = named(Window::default_attributes())
            .with_title("TREM-Lite 設定")
            .with_resizable(false)
            .with_decorations(false);
        let attributes = centered(event_loop, attributes, size);
        let gl = GlWindow::open(event_loop, attributes, &mut self.gl_config, false);
        let gl = match gl {
            Ok(gl) => gl,
            Err(e) => return log::error!(target: "window", "無法開啟設定視窗：{e}"),
        };
        let settings = Settings::new(self.tab, config::get());
        self.settings = Some((gl, settings));
        self.draw_settings();
        if let Some((gl, _)) = &self.settings {
            gl.window.set_visible(true);
            gl.window.focus_window();
        }
        let proxy = self.proxy.clone();
        self.engine.run(move |e| {
            let _ = proxy.send_event(Wake::Stations(e.stations.clone()));
        });
    }

    fn draw_settings(&mut self) {
        let Some((gl, settings)) = &mut self.settings else {
            return;
        };
        settings.set_config(config::get());
        let mut acts = Vec::new();
        let Some(frame) = gl.begin(|ui| acts = settings.show(ui)) else {
            return;
        };
        gl.clear(GROUND);
        gl.finish(frame);
        if self.tab != settings.tab {
            self.tab = settings.tab;
            core::store::save("setting-tab", &self.tab);
        }
        for act in acts {
            self.act_on_settings(act);
        }
    }

    fn act_on_settings(&mut self, act: settings::Act) {
        use settings::Act;
        let Some((gl, settings)) = &mut self.settings else {
            return;
        };
        match act {
            Act::Save(next) => {
                if !config::save(next) {
                    settings.say("儲存失敗：設定檔無法寫入");
                }
                self.config_changed();
            }
            Act::Reset => {
                config::reset();
                settings.say("已還原預設設定");
                autostart::refresh(config::get().on("other-auto-start"));
                self.config_changed();
            }
            Act::Autostart(on) => match autostart::set(on) {
                Ok(()) => {
                    let mut next = config::Config::clone(&config::get());
                    next.set_switch("other-auto-start", on);
                    self.act_on_settings(Act::Save(next));
                }
                Err(e) => settings.say(format!("開機啟動設定失敗：{e}")),
            },
            Act::Preview(clip) => self.audio.preview(clip),
            Act::CheckUpdate => {
                settings.say("正在檢查更新…");
                check_update(self.proxy.clone());
            }
            Act::OpenLogs => {
                if logging::open_folder().is_err() {
                    settings.say("無法開啟日誌資料夾");
                }
            }
            Act::OpenUrl(url) => open_url(url),
            Act::Drag => {
                let _ = gl.window.drag_window();
            }
            Act::Minimize => gl.window.set_minimized(true),
            Act::Close => self.settings = None,
        }
    }

    fn config_changed(&mut self) {
        let config = config::get();
        self.engine.run(move |e| e.set_config(config));
        if let Some((gl, _)) = &mut self.settings {
            gl.soon();
        }
        self.pip_stale = true;
    }

    // ─── the PiP window ─────────────────────────────────────────────────────

    /// PiP stands in for the main window while that is hidden and there is
    /// something to tell.
    fn update_pip(&mut self, event_loop: &ActiveEventLoop) {
        self.pip_stale = false;
        let alerting = self.view.alerting();
        if !alerting {
            self.pip_dismissed = false;
        }
        let on = config::get().on("show-pip");
        let wanted = alerting && on && self.main_hidden() && !self.pip_dismissed;
        if wanted == self.pip.is_some() {
            return;
        }
        if !wanted {
            log::info!(target: "window", "隱藏子母畫面");
            self.pip = None;
            return;
        }
        let attributes = named(Window::default_attributes())
            .with_title("TREM Lite PiP")
            .with_inner_size(LogicalSize::<f32>::from(pip::SIZE))
            .with_position(LogicalPosition::new(0.0, 0.0))
            .with_resizable(false)
            .with_decorations(false)
            .with_window_level(WindowLevel::AlwaysOnTop)
            // The keyboard stays where the user is typing.
            .with_active(false);
        let attributes = off_taskbar(attributes);
        match GlWindow::open(event_loop, attributes, &mut self.gl_config, false) {
            Ok(gl) => {
                log::info!(target: "window", "顯示子母畫面");
                leave_focus(&gl.window);
                self.pip = Some(gl);
                self.draw_pip(event_loop);
                if let Some(gl) = &self.pip {
                    gl.window.set_visible(true);
                }
            }
            Err(e) => log::error!(target: "window", "無法顯示子母畫面：{e}"),
        }
    }

    fn draw_pip(&mut self, event_loop: &ActiveEventLoop) {
        let Some(gl) = &mut self.pip else { return };
        let panel = &self.view.panel;
        let mut act = None;
        let Some(frame) = gl.begin(|ui| act = pip::show(ui, panel)) else {
            return;
        };
        gl.clear(GROUND);
        gl.finish(frame);
        match act {
            Some(pip::Act::Drag) => {
                let _ = gl.window.drag_window();
            }
            Some(pip::Act::Return) => self.focus_main(event_loop),
            Some(pip::Act::Close) => {
                self.pip_dismissed = true;
                self.update_pip(event_loop);
            }
            None => {}
        }
    }

    /// Something happened that the window may come forward for.
    fn surface(&mut self, event_loop: &ActiveEventLoop, critical: bool, pip: bool) {
        self.pip_dismissed = false;
        self.update_pip(event_loop);
        if pip && self.pip.is_some() {
            return;
        }
        let how = if critical { "緊急" } else { "一般" };
        log::info!(target: "window", "要求使用者注意（{how}），並叫出主視窗");
        self.focus_main(event_loop);
        if let Some(main) = &self.main {
            let kind = if critical {
                UserAttentionType::Critical
            } else {
                UserAttentionType::Informational
            };
            main.gl.window.request_user_attention(Some(kind));
        }
    }

    // ─── what comes in ──────────────────────────────────────────────────────

    fn effect(&mut self, event_loop: &ActiveEventLoop, effect: Effect) {
        match effect {
            Effect::Show(view) => {
                self.view = view;
                for gl in [self.main.as_mut().map(|m| &mut m.gl), self.pip.as_mut()] {
                    gl.into_iter().for_each(GlWindow::soon);
                }
                self.update_pip(event_loop);
            }
            Effect::Camera(aim) => {
                if let Some(main) = &mut self.main {
                    if let Some(map) = &mut main.map {
                        map.aim(&aim);
                    }
                    main.gl.soon();
                }
            }
            Effect::Surface { critical, pip } => self.surface(event_loop, critical, pip),
            Effect::HideSettings => self.settings = None,
            Effect::Restart => updater::restart(self.main_hidden()),
            // The rest never comes here (main.rs).
            _ => {}
        }
    }

    fn tray(&mut self, event_loop: &ActiveEventLoop, act: tray::Act) {
        match act {
            tray::Act::Toggle if self.main_hidden() => {
                log::info!(target: "tray", "點擊圖示：叫出主視窗");
                self.focus_main(event_loop);
            }
            tray::Act::Toggle => {
                log::info!(target: "tray", "點擊圖示：收起主視窗");
                self.hide_main(event_loop);
            }
            tray::Act::Show => {
                log::info!(target: "tray", "顯示視窗");
                self.focus_main(event_loop);
            }
            tray::Act::Restart => {
                log::info!(target: "tray", "重新啟動");
                launch::restart();
            }
            tray::Act::Quit => {
                log::info!(target: "tray", "結束程式");
                event_loop.exit();
            }
        }
    }

    fn main_event(&mut self, event_loop: &ActiveEventLoop, event: &WindowEvent) {
        match event {
            WindowEvent::CloseRequested => {
                log::info!(target: "window", "關閉主視窗：縮到系統匣，繼續監測");
                self.hide_main(event_loop);
            }
            WindowEvent::RedrawRequested => self.draw_main(),
            _ => {
                let Some(main) = &mut self.main else { return };
                if matches!(event, WindowEvent::Resized(_)) {
                    main.resized = Some(Instant::now());
                }
                main.gl.event(event);
            }
        }
    }

    /// Looks whether the main window was minimised, and aims a map whose
    /// window has settled.
    fn look(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let Some(main) = &mut self.main else { return };
        if main.resized.is_some_and(|at| now - at >= SETTLED) {
            main.resized = None;
            if !core::locked() {
                self.engine.run(|e| e.aim_again());
            }
        }
        if now < self.look_at || !main.shown {
            return;
        }
        self.look_at = now + LOOK;
        let minimized = main.gl.window.is_minimized().unwrap_or(false);
        if minimized != main.minimized {
            main.minimized = minimized;
            main.gl.soon();
            self.main_changed(event_loop);
        }
    }
}

impl ApplicationHandler<Wake> for App {
    fn resumed(&mut self, _: &ActiveEventLoop) {
        if self.tray.is_none() {
            match tray::build(&self.proxy) {
                Ok(tray) => self.tray = Some(tray),
                Err(e) => log::warn!(target: "tray", "無法建立系統匣圖示：{e}"),
            }
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, wake: Wake) {
        match wake {
            Wake::Effect(effect) => self.effect(event_loop, effect),
            Wake::Reveal { hidden } => {
                markers::HIDDEN.clear();
                markers::RELAUNCH.clear();
                if hidden {
                    log::info!(target: "app", "隱藏啟動（開機自動啟動或更新後重啟）：只在系統匣");
                    set_dock(false);
                } else {
                    self.focus_main(event_loop);
                }
            }
            Wake::MapReady => {
                if let Some(main) = &mut self.main {
                    main.gl.soon();
                }
            }
            Wake::Focus => self.focus_main(event_loop),
            Wake::Tray(act) => self.tray(event_loop, act),
            Wake::Stations(stations) => {
                if let Some((gl, settings)) = &mut self.settings {
                    settings.set_stations(stations);
                    gl.soon();
                }
            }
            Wake::Say(words) => {
                if let Some((gl, settings)) = &mut self.settings {
                    settings.say(words);
                    gl.soon();
                }
            }
        }
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let redraw = matches!(event, WindowEvent::RedrawRequested);
        let closed = matches!(event, WindowEvent::CloseRequested);
        if self.main.as_ref().is_some_and(|m| m.gl.window.id() == id) {
            self.main_event(event_loop, &event);
        } else if self
            .settings
            .as_ref()
            .is_some_and(|s| s.0.window.id() == id)
        {
            if closed {
                self.settings = None;
            } else if redraw {
                self.draw_settings();
            } else if let Some((gl, _)) = &mut self.settings {
                gl.event(&event);
            }
        } else if self.pip.as_ref().is_some_and(|w| w.window.id() == id) {
            if closed {
                self.pip_dismissed = true;
                self.update_pip(event_loop);
            } else if redraw {
                self.draw_pip(event_loop);
            } else if let Some(gl) = &mut self.pip {
                gl.event(&event);
            }
        }
    }

    /// Asks for the frames that are due, and sleeps until the next one is.
    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if std::mem::take(&mut self.want_settings) {
            self.open_settings(event_loop);
        }
        if self.pip_stale {
            self.update_pip(event_loop);
        }
        self.look(event_loop);

        let now = Instant::now();
        let mut wake = None::<Instant>;
        let mut at = |at: Instant| wake = Some(wake.map_or(at, |w| w.min(at)));
        if let Some(main) = &self.main {
            if main.shown {
                at(self.look_at);
            }
            if let Some(resized) = main.resized {
                at(resized + SETTLED);
            }
        }
        let main = self.main.as_mut().filter(|m| !m.hidden());
        let windows = [
            main.map(|m| &mut m.gl),
            self.settings.as_mut().map(|s| &mut s.0),
            self.pip.as_mut(),
        ];
        for gl in windows.into_iter().flatten().filter(|gl| gl.seen()) {
            if gl.next <= now {
                gl.window.request_redraw();
                // Until it is drawn there is nothing more to wait for.
            } else {
                at(gl.next);
            }
        }
        event_loop.set_control_flow(wake.map_or(ControlFlow::Wait, ControlFlow::WaitUntil));
    }

    fn exiting(&mut self, _: &ActiveEventLoop) {
        self.engine.run(|e| e.quit());
        self.tray = None;
        self.pip = None;
        self.settings = None;
        self.main = None;
    }
}

// ─── the system's part ──────────────────────────────────────────────────────

/// Open in the browser, on a thread of its own: the system may take its time.
pub fn open_url(url: &str) {
    if let Err(e) = open::that_detached(url) {
        log::warn!(target: "app", "無法開啟 {url}：{e}");
    }
}

/// What the settings' button does: look, download, and say how it goes.
fn check_update(proxy: EventLoopProxy<Wake>) {
    log::info!(target: "update", "使用者按下「檢查更新」");
    rt::spawn(async move {
        let say = |words: String| {
            let _ = proxy.send_event(Wake::Say(words));
        };
        // One message for each percent, not for each piece that comes in.
        let said = AtomicU64::new(u64::MAX);
        let progress = |done: u64, total: Option<u64>| {
            let percent = total.map_or(0, |total| done * 100 / total.max(1));
            if said.swap(percent, Ordering::Relaxed) != percent {
                say(match total {
                    Some(_) => format!("下載更新中… {percent}%"),
                    None => "下載更新中…".into(),
                });
            }
        };
        say(match updater::check(progress).await {
            Ok(Found::Staged(version)) => {
                format!("已下載 {}，下次啟動時更新", version::label(&version))
            }
            Ok(Found::UpToDate) => {
                let now = version::label(env!("CARGO_PKG_VERSION"));
                format!("已是最新版本（{now}）")
            }
            Err(e) => format!("檢查更新失敗：{e}"),
        });
    });
}

/// The app's icon: its pixels, and how wide it is.
fn icon() -> (Vec<u8>, u32) {
    let file = include_bytes!("../../icons/128x128.png");
    let mut decoder = png::Decoder::new(std::io::Cursor::new(file.as_slice()));
    decoder.set_transformations(png::Transformations::ALPHA | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().expect("a PNG of ours");
    let mut pixels = vec![0; reader.output_buffer_size().expect("a small one")];
    let info = reader.next_frame(&mut pixels).expect("a whole one");
    (pixels, info.width)
}

/// What every window of the app is given: its icon, a dark frame, and the name
/// that the desktop knows the app by.
fn named(attributes: WindowAttributes) -> WindowAttributes {
    let (pixels, side) = icon();
    let icon = Icon::from_rgba(pixels, side, side).ok();
    let attributes = attributes
        .with_window_icon(icon.clone())
        .with_theme(Some(Theme::Dark));
    // The title bar's is another than the taskbar's there.
    #[cfg(windows)]
    let attributes =
        winit::platform::windows::WindowAttributesExtWindows::with_taskbar_icon(attributes, icon);
    #[cfg(all(unix, not(target_os = "macos")))]
    let attributes = {
        use winit::platform::{wayland, x11};
        let name = "trem-lite";
        let attributes = x11::WindowAttributesExtX11::with_name(attributes, name, name);
        wayland::WindowAttributesExtWayland::with_name(attributes, name, name)
    };
    attributes
}

fn off_taskbar(attributes: WindowAttributes) -> WindowAttributes {
    #[cfg(windows)]
    let attributes = {
        use winit::platform::windows::WindowAttributesExtWindows;
        attributes.with_skip_taskbar(true)
    };
    #[cfg(all(unix, not(target_os = "macos")))]
    let attributes = {
        use winit::platform::x11::{WindowAttributesExtX11, WindowType};
        attributes.with_x11_window_type(vec![WindowType::Utility])
    };
    attributes
}

/// Has a window that is about to appear leave the keyboard where it is, which
/// winit's `with_active` does on Windows and macOS only.
fn leave_focus(window: &Window) {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
        use x11rb::connection::Connection;
        use x11rb::protocol::xproto::{AtomEnum, ConnectionExt as _, PropMode};
        use x11rb::wrapper::ConnectionExt as _;

        let Ok(RawWindowHandle::Xlib(handle)) = window.window_handle().map(|h| h.as_raw()) else {
            return;
        };
        // No time at which the user asked for it: <https://specifications.freedesktop.org/wm-spec/latest/ar01s05.html#id-1.6.13>
        let told = || -> Result<(), Box<dyn std::error::Error>> {
            let (display, _) = x11rb::connect(None)?;
            let name = display
                .intern_atom(false, b"_NET_WM_USER_TIME")?
                .reply()?
                .atom;
            let window = handle.window as u32;
            let (kind, mode) = (AtomEnum::CARDINAL, PropMode::REPLACE);
            display
                .change_property32(mode, window, name, kind, &[0])?
                .check()?;
            Ok(display.flush()?)
        };
        if let Err(e) = told() {
            log::debug!(target: "window", "子母畫面可能會拿走鍵盤焦點：{e}");
        }
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    let _ = window;
}

/// Wayland places windows itself, and does not hide them.
fn wayland(event_loop: &ActiveEventLoop) -> bool {
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        use winit::platform::wayland::ActiveEventLoopExtWayland;
        event_loop.is_wayland()
    }
    #[cfg(not(all(unix, not(target_os = "macos"))))]
    {
        let _ = event_loop;
        false
    }
}

/// In the middle of the first screen. Given before the window exists: a
/// window manager places one that does not say where it belongs.
fn centered(
    event_loop: &ActiveEventLoop,
    attributes: WindowAttributes,
    size: LogicalSize<f64>,
) -> WindowAttributes {
    let attributes = attributes.with_inner_size(size);
    let monitor = event_loop
        .primary_monitor()
        .or_else(|| event_loop.available_monitors().next());
    let Some(monitor) = monitor else {
        return attributes;
    };
    let (at, room) = (monitor.position(), monitor.size());
    let size = size.to_physical::<i32>(monitor.scale_factor());
    let middle = |from: i32, room: u32, size: i32| from + ((room as i32 - size) / 2).max(0);
    attributes.with_position(PhysicalPosition::new(
        middle(at.x, room.width, size.width),
        middle(at.y, room.height, size.height),
    ))
}

/// macOS: the Dock icon follows the main window. It is there while the window
/// is open — on screen, behind other windows or minimised — and a click on it
/// brings the window to the front. Closed to the tray, the window has no Dock
/// icon: the tray is the way back.
fn set_dock(visible: bool) {
    #[cfg(target_os = "macos")]
    {
        use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
        use objc2_foundation::MainThreadMarker;
        let Some(main_thread) = MainThreadMarker::new() else {
            return;
        };
        let policy = if visible {
            NSApplicationActivationPolicy::Regular
        } else {
            NSApplicationActivationPolicy::Accessory
        };
        NSApplication::sharedApplication(main_thread).setActivationPolicy(policy);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = visible;
}
