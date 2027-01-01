//! TREM Lite: earthquake early warnings, live intensity and earthquake reports
//! for Taiwan, on the desktop.
//!
//! The engine (src/core) hears the server and decides what there is to tell,
//! on a thread of its own; sounds, speech and notifications go out from here,
//! and the windows (src/shell) show the rest. docs/architecture.md has the
//! whole of it.

// A release build opens no console beside its window.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod audio;
mod autostart;
mod awake;
mod config;
mod core;
mod http;
mod instance;
mod launch;
mod logging;
mod map;
mod math;
mod ml_intensity;
mod notify;
mod ntp;
mod paths;
mod rt;
mod shell;
mod speech;
mod ui;
mod updater;
mod version;

use std::sync::{Arc, OnceLock};

use winit::event_loop::EventLoopProxy;

use crate::audio::AudioEngine;
use crate::core::{Effect, Engine, Handle};
use crate::shell::{App, Wake};
use crate::speech::Speech;

fn main() {
    awake::keep_awake();
    launch::remember_exe();
    let local = match paths::local() {
        Ok(dir) => dir,
        Err(e) => return eprintln!("no place for the app's data: {e}"),
    };
    // Another copy is running: its window has come up instead.
    if !instance::claim(&local) {
        return;
    }
    logging::init();
    log::info!(
        target: "app",
        "TREM-Lite {} 啟動｜{}｜參數 {:?}",
        env!("CARGO_PKG_VERSION"),
        version::system(),
        std::env::args().skip(1).collect::<Vec<_>>(),
    );
    awake::log_state();

    let event_loop = match shell::event_loop() {
        Ok(event_loop) => event_loop,
        Err(e) => {
            log::error!(target: "window", "沒有可用的桌面：{e}");
            eprintln!("no desktop to open a window on: {e}");
            launch::exit();
        }
    };
    let proxy = event_loop.create_proxy();

    let config = config::load();
    http::init();
    core::clock::start();
    rt::spawn(ml_intensity::prepare(local.join("models")));
    notify::register();
    autostart::refresh(config.on("other-auto-start"));

    let hidden = launch::starts_hidden();
    let audio = Arc::new(AudioEngine::new());
    let engine = start_engine(proxy.clone(), audio.clone(), config, hidden);

    let focus = proxy.clone();
    instance::listen(&local, move |args| {
        log::info!(target: "app", "第二次啟動（參數 {args}）：叫出已經在跑的主視窗");
        let _ = focus.send_event(Wake::Focus);
    });
    // The updater decides when the window opens: an update staged earlier is
    // installed first.
    let (reveal, staged) = (proxy.clone(), engine.clone());
    updater::start(
        move || {
            let _ = reveal.send_event(Wake::Reveal { hidden });
        },
        move |version| {
            let version = version.to_string();
            staged.run(move |e| e.update_staged(&version));
        },
    );

    let mut app = App::new(proxy, engine, audio);
    if let Err(e) = event_loop.run_app(&mut app) {
        log::error!(target: "window", "視窗系統中止：{e}");
    }
    launch::exit()
}

/// Starts the engine. What it wants heard goes straight there, whatever the
/// windows are doing; what it wants seen goes to them.
fn start_engine(
    windows: EventLoopProxy<Wake>,
    audio: Arc<AudioEngine>,
    config: Arc<config::Config>,
    hidden: bool,
) -> Handle {
    let engine = Arc::new(OnceLock::<Handle>::new());
    let told = engine.clone();
    let speech = Speech::start(move |token| {
        if let Some(engine) = told.get() {
            engine.spoken(token);
        }
    });
    let out = move |effect| match effect {
        Effect::Enqueue(queue, sound) => audio.enqueue(queue, sound),
        Effect::Play(sound) => audio.play(sound),
        Effect::ClearQueue(queue) => audio.clear(queue),
        Effect::StopSounds => audio.stop_all(),
        Effect::Notify { title, body } => notify::show(title, body),
        Effect::Say {
            text,
            interrupt,
            token,
        } => speech.say(text, interrupt, token),
        Effect::StopSpeech => speech.stop(),
        Effect::OpenUrl(url) => shell::open_url(&url),
        seen => {
            let _ = windows.send_event(Wake::Effect(seen));
        }
    };
    let handle = Engine::start(out, config, hidden);
    let _ = engine.set(handle.clone());
    handle
}
