//! Starting with the system, for this user. The entry is the one the app has
//! always had, under the same name, so an older version's is taken over.

use crate::launch;

/// What the entry starts the app with, to tell such a start from the user's.
pub const ARG: &str = "--start";

const NAME: &str = "TREM-Lite";

pub fn set(on: bool) -> Result<(), String> {
    if on {
        system::enable(launch::exe()?)
    } else {
        system::disable()
    }
}

/// At each launch: the app may have been moved since the entry was written. A
/// development build leaves the installed one's alone.
pub fn refresh(on: bool) {
    if !on || cfg!(debug_assertions) {
        return;
    }
    if let Err(e) = set(true) {
        log::warn!(target: "app", "開機自動啟動的項目無法更新：{e}");
    }
}

/// Removes a file that may not be there.
#[cfg(not(windows))]
fn remove(path: &std::path::Path) -> Result<(), String> {
    match std::fs::remove_file(path) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
        _ => Ok(()),
    }
}

#[cfg(not(windows))]
fn write(path: &std::path::Path, text: &str) -> Result<(), String> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    std::fs::write(path, text).map_err(|e| e.to_string())
}

/// ~/.config/autostart, which every desktop reads.
#[cfg(all(unix, not(target_os = "macos")))]
mod system {
    use std::path::{Path, PathBuf};

    use super::{ARG, NAME};

    fn path() -> Result<PathBuf, String> {
        let dir = dirs::config_dir().ok_or("no config directory")?;
        Ok(dir.join("autostart").join(format!("{NAME}.desktop")))
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        super::write(&path()?, &entry(&exe.to_string_lossy()))
    }

    pub fn disable() -> Result<(), String> {
        super::remove(&path()?)
    }

    fn entry(exe: &str) -> String {
        // The desktop entry specification's quoting: in the quotes, and once
        // more because it is a string.
        let mut quoted = String::new();
        for c in exe.chars() {
            match c {
                '"' | '`' | '$' => quoted.extend(["\\\\", &c.to_string()]),
                '\\' => quoted.push_str("\\\\\\\\"),
                '%' => quoted.push_str("%%"),
                c => quoted.push(c),
            }
        }
        format!(
            "[Desktop Entry]\nType=Application\nVersion=1.0\nName={NAME}\n\
             Comment={NAME} startup script\nExec=\"{quoted}\" {ARG}\n\
             StartupNotify=false\nTerminal=false\n"
        )
    }

    #[test]
    fn an_entry_starts_the_app() {
        let entry = entry("/opt/a b/trem$lite");
        assert!(entry.contains("\nExec=\"/opt/a b/trem\\\\$lite\" --start\n"));
    }
}

/// A launch agent.
#[cfg(target_os = "macos")]
mod system {
    use std::path::{Path, PathBuf};

    use super::{ARG, NAME};

    fn path() -> Result<PathBuf, String> {
        let home = dirs::home_dir().ok_or("no home directory")?;
        Ok(home.join(format!("Library/LaunchAgents/{NAME}.plist")))
    }

    pub fn enable(exe: &Path) -> Result<(), String> {
        let exe = exe.to_string_lossy();
        let exe = exe.replace('&', "&amp;").replace('<', "&lt;");
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
  <key>Label</key>
  <string>{NAME}</string>
  <key>ProgramArguments</key>
  <array><string>{exe}</string><string>{ARG}</string></array>
  <key>RunAtLoad</key>
  <true/>
</dict>
</plist>
"#
        );
        super::write(&path()?, &plist)
    }

    pub fn disable() -> Result<(), String> {
        super::remove(&path()?)
    }
}

/// The user's Run key, and Task Manager's note of whether it is allowed.
#[cfg(windows)]
mod system {
    use std::io::ErrorKind;
    use std::path::Path;

    use winreg::enums::{RegType, HKEY_CURRENT_USER, KEY_SET_VALUE};
    use winreg::{RegKey, RegValue};

    use super::{ARG, NAME};

    const RUN: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Run";
    const APPROVED: &str =
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";

    pub fn enable(exe: &Path) -> Result<(), String> {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let write = || {
            let (run, _) = user.create_subkey(RUN)?;
            run.set_value(NAME, &format!("\"{}\" {ARG}", exe.display()))?;
            // Turned off there before, it would stay off.
            let on = RegValue {
                bytes: vec![2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0].into(),
                vtype: RegType::REG_BINARY,
            };
            if let Ok(approved) = user.open_subkey_with_flags(APPROVED, KEY_SET_VALUE) {
                approved.set_raw_value(NAME, &on)?;
            }
            Ok::<_, std::io::Error>(())
        };
        write().map_err(|e| e.to_string())
    }

    pub fn disable() -> Result<(), String> {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let run = user.open_subkey_with_flags(RUN, KEY_SET_VALUE);
        match run.and_then(|run| run.delete_value(NAME)) {
            Err(e) if e.kind() != ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}
