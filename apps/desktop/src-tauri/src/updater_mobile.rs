//! OTA is desktop-only, but `generate_handler!` cannot take a `#[cfg]`: the
//! commands exist everywhere and do nothing here.

#[tauri::command]
pub fn update_check() -> Result<(), String> {
    Err("updates are desktop-only".into())
}

#[tauri::command]
pub fn update_pending() -> Option<String> {
    None
}

#[tauri::command]
pub fn update_restart() {}
