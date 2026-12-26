mod audio;
mod awake;
mod config;
mod http;
mod launch;
mod logging;
mod math;
mod ml_intensity;
mod ntp;
#[cfg(desktop)]
mod tray;
#[cfg(desktop)]
mod updater;
#[cfg(not(desktop))]
#[path = "updater_mobile.rs"]
mod updater;
mod version;
mod window;

use audio::AudioEngine;
use http::proxy::ProxyState;
use tauri::{Manager, WindowEvent};

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    awake::keep_awake();
    let builder = tauri::Builder::default();

    // Single-instance must be registered first (desktop only).
    #[cfg(desktop)]
    let builder = builder.plugin(tauri_plugin_single_instance::init(|app, args, _cwd| {
        // Second launch → focus the existing main window (same as window_focus).
        log::info!(target: "app", "第二次啟動（參數 {:?}）：叫出已經在跑的主視窗", &args[1.min(args.len())..]);
        window::focus_main(app);
    }));

    let builder = builder
        .plugin(tauri_plugin_os::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_http::init())
        .plugin(tauri_plugin_fs::init())
        .plugin(tauri_plugin_notification::init());

    #[cfg(desktop)]
    let builder = builder
        .manage(updater::UpdaterState::default())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .plugin(tauri_plugin_autostart::init(
            tauri_plugin_autostart::MacosLauncher::LaunchAgent,
            Some(vec![launch::LOGIN_ARG]),
        ));

    builder
        .manage(AudioEngine::new())
        .setup(setup)
        .invoke_handler(tauri::generate_handler![
            audio::audio_enqueue,
            audio::audio_play,
            audio::audio_clear,
            audio::audio_stop_all,
            audio::audio_preview,
            config::config_get,
            config::config_set,
            config::config_reset,
            http::http_request,
            http::http_resolve,
            http::http_report,
            math::eew_area_intensity,
            ntp::ntp_sync,
            updater::update_check,
            updater::update_pending,
            updater::update_restart,
            logging::log_write,
            logging::logs_open,
            window::window_focus,
            window::window_request_attention,
            window::window_hide,
            window::window_state,
            window::pip_show,
            window::pip_hide,
        ])
        .on_window_event(on_window_event)
        .build(tauri::generate_context!())
        .expect("error while building tauri application")
        .run(on_run_event);
}

fn setup(app: &mut tauri::App) -> Result<(), Box<dyn std::error::Error>> {
    let app = app.handle();
    logging::init(app);
    log::info!(
        target: "app",
        "TREM-Lite {} 啟動｜{} {} {}｜語系 {}｜參數 {:?}",
        app.package_info().version,
        tauri_plugin_os::platform(),
        tauri_plugin_os::version(),
        tauri_plugin_os::arch(),
        tauri_plugin_os::locale().unwrap_or_else(|| "?".into()),
        std::env::args().skip(1).collect::<Vec<_>>(),
    );
    awake::log_state();
    prepare_intensity_model(app);
    open_http_proxy(app);
    config::ensure_initialized(app);

    let hidden = launch::starts_hidden(app);
    // The updater decides when: an update staged earlier is installed first.
    #[cfg(desktop)]
    updater::start(app, move |app| launch::reveal(app, hidden));
    #[cfg(not(desktop))]
    launch::reveal(app, hidden);
    #[cfg(desktop)]
    tray::build(app)?;

    #[cfg(debug_assertions)]
    if let Some(w) = app.get_webview_window("main") {
        w.open_devtools();
    }
    Ok(())
}

/// The intensity model: read from the app's data, or downloaded there on first
/// launch, then built ahead of the first EEW.
fn prepare_intensity_model(app: &tauri::AppHandle) {
    match app.path().app_local_data_dir() {
        Ok(dir) => {
            let client = tauri_plugin_http::reqwest::Client::builder()
                .user_agent(concat!("TREM-Lite/", env!("CARGO_PKG_VERSION")))
                .build()
                .unwrap_or_default();
            tauri::async_runtime::spawn(ml_intensity::prepare(dir.join("models"), client));
        }
        Err(e) => log::error!("no data dir for the intensity model: {e}"),
    }
}

/// Every buffered HTTP request in the app goes through this proxy (ETag
/// revalidation + gzip + 250 MB SQLite LRU). If it can't open its database the
/// app must still run, so failure only logs.
fn open_http_proxy(app: &tauri::AppHandle) {
    match ProxyState::new(app) {
        Ok(proxy) => {
            app.manage(proxy);
        }
        Err(e) => log::error!("http proxy unavailable: {e}"),
    }
}

/// Closing the main window keeps the monitoring process alive in the system
/// tray, matching the legacy Electron lifecycle.
fn on_window_event(window: &tauri::Window, event: &WindowEvent) {
    if window.label() == "main" {
        if let WindowEvent::CloseRequested { api, .. } = event {
            log::info!(target: "window", "關閉主視窗：縮到系統匣，繼續監測");
            api.prevent_close();
            window::hide_main(window.app_handle());
        }
    }
}

/// A click on the Dock icon while the app runs (macOS): the main window comes
/// back, closed to the tray or minimised. macOS leaves it to the app, and the
/// app did nothing, so a hidden window stayed hidden. And the app's end, which
/// is the last line of every run's log.
#[cfg_attr(not(target_os = "macos"), allow(unused_variables))]
fn on_run_event(app: &tauri::AppHandle, event: tauri::RunEvent) {
    match event {
        #[cfg(target_os = "macos")]
        tauri::RunEvent::Reopen { .. } => {
            log::info!(target: "app", "點擊 Dock 圖示：叫出主視窗");
            window::focus_main(app);
        }
        tauri::RunEvent::Exit => {
            log::info!(target: "app", "程式結束");
            log::logger().flush();
        }
        _ => {}
    }
}
