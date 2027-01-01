//! The system's notifications. They come on top of what the app itself shows
//! and plays: one that cannot be sent is only logged.

use notify_rust::Notification;

/// Run once at the start: what the system knows the app by.
pub fn register() {
    #[cfg(windows)]
    if let Err(e) = register_windows() {
        log::warn!(target: "notify", "系統通知的名稱無法登記：{e}");
    }
    #[cfg(target_os = "macos")]
    if let Err(e) = notify_rust::set_application(crate::paths::IDENTIFIER) {
        log::debug!(target: "notify", "系統通知的名稱無法登記：{e}");
    }
}

/// A notification is shown under a registered name and icon only.
/// <https://learn.microsoft.com/windows/apps/design/shell/tiles-and-notifications/send-local-toast-other-apps>
#[cfg(windows)]
fn register_windows() -> Result<(), String> {
    use windows::core::HSTRING;
    use windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID;
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};

    let id = crate::paths::IDENTIFIER;
    let write = || {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let path = format!(r"Software\Classes\AppUserModelId\{id}");
        let (key, _) = user.create_subkey(path)?;
        key.set_value("DisplayName", &"TREM Lite")?;
        if let Ok(exe) = crate::launch::exe() {
            // Beside the program, where the installer puts it.
            let icon = exe.with_file_name("icon.png");
            if icon.exists() {
                key.set_value("IconUri", &icon.as_os_str())?;
            }
        }
        Ok::<_, std::io::Error>(())
    };
    write().map_err(|e| e.to_string())?;
    // SAFETY: takes a string that outlives the call.
    unsafe { SetCurrentProcessExplicitAppUserModelID(&HSTRING::from(id)) }
        .map_err(|e| e.to_string())
}

/// Shows it from a thread of its own: the system may take its time.
pub fn show(title: String, body: String) {
    let send = move || {
        let mut n = Notification::new();
        n.summary(&title).body(&body);
        #[cfg(all(unix, not(target_os = "macos")))]
        n.appname("TREM Lite").icon("trem-lite");
        #[cfg(windows)]
        n.app_id(crate::paths::IDENTIFIER);
        if let Err(e) = n.show() {
            log::warn!(target: "notify", "系統通知送不出去（{title}）：{e}");
        }
    };
    let thread = std::thread::Builder::new().name("trem-notify".into());
    let _ = thread.spawn(send);
}
