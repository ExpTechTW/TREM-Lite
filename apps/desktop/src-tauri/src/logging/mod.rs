//! 檔案日誌：`{app_data_dir}/logs/YYYY/MM/DD/HH.log`，格式、歸檔與壓縮照 trem-monitor。
//!
//! 每行 `[HH:MM:SS.mmm][LEVEL][target]: 訊息`——到毫秒，因為連線、問候、交接與
//! 一則預警的收到、發布、播音常在同一秒內接連發生。每小時換一個檔，開檔控制代碼留到跨小時
//! 才換，不必每行開關檔案。已經過去的小時壓成 `.log.gz`，超過 7 天的日期目錄整個
//! 刪掉；啟動時做一次，之後每小時再做——這個 app 會連續跑好幾天不重啟，只在啟動
//! 時整理等於沒整理。
//!
//! 用標準的 `log` 門面（`log::info!` 等），writer 自己寫：tauri-plugin-log 能滾轉，
//! 但檔名是平的，做不出按日期分層的目錄。前端的日誌經 [`log_write`] 寫進同一個
//! 檔案，target 是前端模組名（`sse`、`eew`…）；網頁版沒有檔案系統，同樣的格式與
//! 規則改存 localStorage（packages/core/src/lib/logger/logStore.ts）。
//!
//! 寫入的等級：本程式（Rust 模組與前端）到 DEBUG，相依套件到 INFO。

mod archive;
mod file_logger;

use std::fs;
use std::path::PathBuf;
use std::sync::OnceLock;
use std::time::Duration;

use chrono::{Local, TimeZone};
use log::{Level, LevelFilter};
use serde::Deserialize;
use tauri::{AppHandle, Manager};
use tauri_plugin_opener::OpenerExt;

use file_logger::{push_line, FileLogger};

/// 時間長度，照 trem-monitor：`850ms`、`1.2s`、`3m05s`、`2h10m`。
pub fn fmt_dur(d: Duration) -> String {
    let ms = d.as_millis();
    let secs = d.as_secs();
    match secs {
        0 => format!("{ms}ms"),
        1..=59 => format!("{:.1}s", d.as_secs_f64()),
        60..=3599 => format!("{}m{:02}s", secs / 60, secs % 60),
        _ => format!("{}h{:02}m", secs / 3600, secs % 3600 / 60),
    }
}

/// 大小，照 trem-monitor：`512 B`、`1.2 KB`、`3.4 MB`。
pub fn fmt_bytes(n: u64) -> String {
    match n {
        0..=1023 => format!("{n} B"),
        1024..=1_048_575 => format!("{:.1} KB", n as f64 / 1024.0),
        _ => format!("{:.1} MB", n as f64 / 1_048_576.0),
    }
}

static LOGGER: OnceLock<&'static FileLogger> = OnceLock::new();

fn root(app: &AppHandle) -> Result<PathBuf, String> {
    app.path()
        .app_data_dir()
        .map(|d| d.join("logs"))
        .map_err(|e| format!("找不到資料目錄：{e}"))
}

/// 掛上檔案日誌與 panic 記錄，並開始定期整理。在 setup 一開始呼叫：
/// 在它之前的 `log::…!` 不會留下任何東西。
pub fn init(app: &AppHandle) {
    let Ok(root) = root(app) else {
        return;
    };
    if fs::create_dir_all(&root).is_err() {
        return;
    }

    let logger: &'static FileLogger = Box::leak(Box::new(FileLogger::new(root.clone())));
    // The frontend's lines are written even if another logger got there first.
    let _ = LOGGER.set(logger);
    match log::set_logger(logger) {
        Ok(()) => log::set_max_level(LevelFilter::Debug),
        Err(e) => eprintln!(
            "日誌：已經有別的 logger，Rust 的日誌不會寫進 {}：{e}",
            root.display()
        ),
    }

    log_panics();
    archive::remove_old_plugin_logs(app);
    archive::spawn_prune(root);
}

/// panic 印到 stderr 就沒了：release 版沒有終端機，Windows 更是連 stderr 都沒有。
fn log_panics() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        log::error!(
            target: "panic",
            "執行緒 {} panic：{info}\n{}",
            thread.name().unwrap_or("<unnamed>"),
            std::backtrace::Backtrace::force_capture()
        );
        default_hook(info);
    }));
}

/// 前端一行最多幾個字元。
const MAX_JS_CHARS: usize = 8_000;

/// 前端的一行日誌。
#[derive(Deserialize)]
pub struct JsLine {
    /// 發生時間，Unix 毫秒
    t: i64,
    /// `error` `warn` `info` `debug`
    l: String,
    /// 前端模組名，當作 target
    s: String,
    m: String,
}

/// 前端的日誌寫進同一個檔案。前端把同一個工作階段（task）裡產生的行合成一批送來，
/// 這裡也整批排好、一次寫入。
#[tauri::command]
pub fn log_write(lines: Vec<JsLine>) {
    let Some(logger) = LOGGER.get() else {
        return;
    };
    let mut text = String::new();
    for line in lines {
        let level = match line.l.as_str() {
            "error" => Level::Error,
            "warn" => Level::Warn,
            "info" => Level::Info,
            "debug" => Level::Debug,
            _ => continue,
        };
        let at = Local
            .timestamp_millis_opt(line.t)
            .single()
            .unwrap_or_else(Local::now);
        // 一筆的長度設上限（同 trem-monitor）：一個巨大的物件不該把日誌撐爆。
        let mut message = line.m;
        truncate_chars(&mut message, MAX_JS_CHARS);
        push_line(&mut text, &at, level, &line.s, &message);
    }
    if !text.is_empty() {
        logger.append(&text);
    }
}

/// 超過 `max` 個字元就留前 `max` 個，接上「…（截斷）」。
fn truncate_chars(s: &mut String, max: usize) {
    if let Some((cut, _)) = s.char_indices().nth(max) {
        s.truncate(cut);
        s.push_str("…（截斷）");
    }
}

/// 用系統檔案總管開啟日誌資料夾。
#[tauri::command]
pub fn logs_open(app: AppHandle) -> Result<(), String> {
    let dir = root(&app)?;
    fs::create_dir_all(&dir).map_err(|e| format!("建立 {} 失敗：{e}", dir.display()))?;
    log::info!(target: "logging", "開啟日誌資料夾 {}", dir.display());
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_long_message_keeps_its_first_chars() {
        let mut short = "地震".repeat(4);
        truncate_chars(&mut short, 8);
        assert_eq!(short, "地震".repeat(4), "正好上限不截");

        let mut long = "地震".repeat(5);
        truncate_chars(&mut long, 8);
        assert_eq!(long, format!("{}…（截斷）", "地震".repeat(4)));
    }

    #[test]
    fn the_frontends_batch_deserializes() {
        // What lib/logger/writeLog.ts sends: `invoke("log_write", { lines })`.
        let lines: Vec<JsLine> = serde_json::from_str(
            r#"[{"t":1790000000042,"l":"info","s":"sse","m":"trem#1 撥出 https://x"},
                {"t":1790000000043,"l":"debug","s":"http","m":"GET /a → 200"}]"#,
        )
        .unwrap();
        assert_eq!(lines.len(), 2);
        assert_eq!((lines[0].l.as_str(), lines[0].s.as_str()), ("info", "sse"));
        assert_eq!(lines[1].t, 1_790_000_000_043);
    }
}
