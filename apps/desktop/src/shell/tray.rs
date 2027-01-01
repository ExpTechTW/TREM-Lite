//! The tray icon: its menu, and a click that shows or hides the main window.

use std::sync::Arc;

use tray_icon::menu::{Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};
use winit::event_loop::EventLoopProxy;

use super::Wake;
use crate::version;

pub enum Act {
    Toggle,
    Show,
    Restart,
    Quit,
}

/// The icon is there as long as what this returns.
pub fn build(proxy: &EventLoopProxy<Wake>) -> Result<TrayIcon, String> {
    let name = format!("TREM Lite {}", version::label(env!("CARGO_PKG_VERSION")));
    let item = |id: &str, text: &str, on| MenuItem::with_id(id, text, on, None);
    let menu = Menu::with_items(&[
        &item("version", &name, false),
        &PredefinedMenuItem::separator(),
        &item("show", "顯示視窗", true),
        &item("restart", "重新啟動", true),
        &item("quit", "結束程式", true),
    ]);

    let menu_proxy = proxy.clone();
    MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
        let act = match event.id().as_ref() {
            "show" => Act::Show,
            "restart" => Act::Restart,
            "quit" => Act::Quit,
            _ => return,
        };
        let _ = menu_proxy.send_event(Wake::Tray(act));
    })));
    let click_proxy = proxy.clone();
    TrayIconEvent::set_event_handler(Some(move |event| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = event
        {
            let _ = click_proxy.send_event(Wake::Tray(Act::Toggle));
        }
    }));

    let (pixels, side) = super::icon();
    let icon = tray_icon::Icon::from_rgba(pixels, side, side).map_err(|e| e.to_string())?;
    TrayIconBuilder::new()
        .with_icon(icon)
        .with_tooltip(&name)
        .with_menu(Box::new(menu.map_err(|e| e.to_string())?))
        .with_menu_on_left_click(false)
        .build()
        .map_err(|e| e.to_string())
}
