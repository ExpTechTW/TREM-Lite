//! The tray icon: its menu, and a click that shows or hides the main window.

use tauri::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use tauri::{AppHandle, Manager};

use crate::{version, window};

pub fn build(app: &AppHandle) -> Result<(), Box<dyn std::error::Error>> {
    let name = format!(
        "TREM Lite {}",
        version::label(&app.package_info().version.to_string())
    );
    let version = MenuItem::with_id(app, "version", &name, false, None::<&str>)?;
    let separator = PredefinedMenuItem::separator(app)?;
    let show = MenuItem::with_id(app, "show", "顯示視窗", true, None::<&str>)?;
    let restart = MenuItem::with_id(app, "restart", "重新啟動", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "結束程式", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&version, &separator, &show, &restart, &quit])?;
    let icon = app
        .default_window_icon()
        .cloned()
        .ok_or("bundled application icon is unavailable")?;

    TrayIconBuilder::new()
        .icon(icon)
        .tooltip(&name)
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(on_menu_event)
        .on_tray_icon_event(on_icon_event)
        .build(app)?;
    Ok(())
}

fn on_menu_event(app: &AppHandle, event: MenuEvent) {
    match event.id().as_ref() {
        "show" => {
            log::info!(target: "tray", "顯示視窗");
            window::focus_main(app);
        }
        "restart" => {
            log::info!(target: "tray", "重新啟動");
            app.restart();
        }
        "quit" => {
            log::info!(target: "tray", "結束程式");
            app.exit(0);
        }
        _ => {}
    }
}

fn on_icon_event(tray: &TrayIcon, event: TrayIconEvent) {
    let TrayIconEvent::Click {
        button: MouseButton::Left,
        button_state: MouseButtonState::Up,
        ..
    } = event
    else {
        return;
    };
    let app = tray.app_handle();
    let Some(main) = app.get_webview_window("main") else {
        return;
    };
    if main.is_visible().unwrap_or(false) {
        log::info!(target: "tray", "點擊圖示：收起主視窗");
        window::hide_main(app);
    } else {
        log::info!(target: "tray", "點擊圖示：叫出主視窗");
        window::focus_main(app);
    }
}
