//! 寫日誌檔的 logger：一行的格式、誰的什麼等級要寫、寫進哪個小時的檔。

use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

use chrono::{DateTime, Datelike, Local, Timelike};
use log::{Level, Log, Metadata, Record};

/// 本程式 Rust 模組的 target 前綴：`trem_lite::audio` 寫成 `audio`。
const CRATE: &str = "trem_lite";

struct Sink {
    /// 目前開著的檔案與它對應的小時鍵（YYYYMMDDHH）
    open: Option<(i64, File)>,
    root: PathBuf,
}

impl Sink {
    /// 取得這個時間點該寫的檔案，跨小時就換一個。
    fn file_for(&mut self, at: &DateTime<Local>) -> Option<&mut File> {
        let key = at.year() as i64 * 1_000_000
            + at.month() as i64 * 10_000
            + at.day() as i64 * 100
            + at.hour() as i64;

        if self.open.as_ref().is_none_or(|(k, _)| *k != key) {
            let dir = self
                .root
                .join(format!("{:04}", at.year()))
                .join(format!("{:02}", at.month()))
                .join(format!("{:02}", at.day()));
            fs::create_dir_all(&dir).ok()?;
            let file = OpenOptions::new()
                .create(true)
                .append(true)
                .open(dir.join(format!("{:02}.log", at.hour())))
                .ok()?;
            self.open = Some((key, file));
        }
        self.open.as_mut().map(|(_, f)| f)
    }
}

pub struct FileLogger {
    sink: Mutex<Sink>,
}

impl FileLogger {
    pub fn new(root: PathBuf) -> Self {
        Self {
            sink: Mutex::new(Sink { open: None, root }),
        }
    }

    /// 寫下已經排好的一或多行（[`push_line`]）：一次上鎖、一次寫入。寫進哪個檔
    /// 看的是現在，跨小時邊界時晚到幾毫秒的行不會把上一小時的檔再開回來。
    pub fn append(&self, lines: &str) {
        if cfg!(debug_assertions) {
            eprint!("{lines}");
        }
        if let Ok(mut sink) = self.sink.lock() {
            if let Some(file) = sink.file_for(&Local::now()) {
                let _ = file.write_all(lines.as_bytes());
            }
        }
    }
}

/// 在 `out` 後面接上一行 `[HH:MM:SS.mmm][LEVEL][target]: 訊息`。
pub fn push_line(
    out: &mut String,
    at: &DateTime<Local>,
    level: Level,
    target: &str,
    msg: &dyn std::fmt::Display,
) {
    use std::fmt::Write as _;
    // 寫進 String 不會失敗。
    let _ = writeln!(
        out,
        "[{:02}:{:02}:{:02}.{:03}][{}][{}]: {}",
        at.hour(),
        at.minute(),
        at.second(),
        at.timestamp_subsec_millis().min(999),
        level,
        target,
        msg,
    );
}

/// 本程式的模組路徑寫成 crate 底下第一層的模組名：一個模組拆成資料夾，日誌裡還是
/// 同一個名字。自訂 target（`log::info!(target: "app", …)`）照舊。
fn short_target(target: &str) -> &str {
    let Some(path) = target.strip_prefix(CRATE) else {
        return target;
    };
    let path = path.trim_start_matches("::");
    match path.split_once("::").map_or(path, |(top, _)| top) {
        "" => "app",
        // 收進 `http/` 之前是兩個模組，日誌沿用那兩個名字。
        "http" if path == "http::endpoints" => "endpoints",
        "http" => "http_proxy",
        // 這三層只是資料夾：名字在底下。
        folder @ ("core" | "map" | "ui") => path
            .strip_prefix(folder)
            .and_then(|rest| rest.strip_prefix("::"))
            .map_or(folder, |rest| rest.split("::").next().unwrap_or(rest)),
        top => top,
    }
}

/// 本程式的 target：本 crate 的模組，或沒有 `::` 的自訂 target。
fn is_ours(target: &str) -> bool {
    target.starts_with(CRATE) || !target.contains("::")
}

impl Log for FileLogger {
    fn enabled(&self, metadata: &Metadata) -> bool {
        let max = if is_ours(metadata.target()) {
            Level::Debug
        } else {
            Level::Warn
        };
        metadata.level() <= max
    }

    fn log(&self, record: &Record) {
        if self.enabled(record.metadata()) {
            let target = short_target(record.target());
            let mut line = String::new();
            push_line(
                &mut line,
                &Local::now(),
                record.level(),
                target,
                record.args(),
            );
            self.append(&line);
        }
    }

    fn flush(&self) {
        if let Ok(mut sink) = self.sink.lock() {
            if let Some((_, f)) = sink.open.as_mut() {
                let _ = f.flush();
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn a_line_is_trem_monitors_format() {
        let at = Local.with_ymd_and_hms(2026, 9, 29, 3, 5, 9).unwrap()
            + chrono::Duration::milliseconds(42);
        let mut text = String::new();
        push_line(&mut text, &at, Level::Info, "sse", &"trem 已連線");
        assert_eq!(text, "[03:05:09.042][INFO][sse]: trem 已連線\n");
        // 一批的行一個接一個
        push_line(&mut text, &at, Level::Warn, "http", &"x");
        assert_eq!(
            text,
            "[03:05:09.042][INFO][sse]: trem 已連線\n[03:05:09.042][WARN][http]: x\n"
        );
    }

    #[test]
    fn targets_drop_the_crate_name_and_keep_custom_ones() {
        assert_eq!(short_target("trem_lite::updater"), "updater");
        assert_eq!(short_target("trem_lite"), "app");
        assert_eq!(short_target("panic"), "panic");
        assert_eq!(short_target("reqwest::connect"), "reqwest::connect");
        assert!(is_ours("trem_lite::audio") && is_ours("sse"));
        assert!(!is_ours("reqwest::connect"));
    }

    #[test]
    fn a_module_split_into_files_keeps_its_label() {
        for (path, label) in [
            ("http", "http_proxy"),
            ("http::proxy", "http_proxy"),
            ("http::endpoints", "endpoints"),
            ("audio::engine", "audio"),
            ("updater::channel", "updater"),
        ] {
            assert_eq!(short_target(&format!("{CRATE}::{path}")), label);
        }
    }

    #[test]
    fn debug_is_written_for_ours_and_info_for_dependencies() {
        let logger = FileLogger::new(PathBuf::new());
        let meta = |level, target| Metadata::builder().level(level).target(target).build();
        assert!(logger.enabled(&meta(Level::Debug, "trem_lite::audio")));
        assert!(!logger.enabled(&meta(Level::Trace, "trem_lite::audio")));
        assert!(logger.enabled(&meta(Level::Warn, "zbus::connection")));
        assert!(!logger.enabled(&meta(Level::Info, "zbus::connection")));
    }

    #[test]
    fn a_new_hour_opens_a_new_file() {
        let tmp = std::env::temp_dir().join(format!("trem-lite-log-path-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let mut sink = Sink {
            open: None,
            root: tmp.clone(),
        };

        let at = Local.with_ymd_and_hms(2026, 7, 29, 9, 30, 0).unwrap();
        assert!(sink.file_for(&at).is_some());
        assert!(
            tmp.join("2026/07/29/09.log").exists(),
            "路徑要是 YYYY/MM/DD/HH.log"
        );

        let next = Local.with_ymd_and_hms(2026, 7, 29, 10, 0, 0).unwrap();
        assert!(sink.file_for(&next).is_some());
        assert!(tmp.join("2026/07/29/10.log").exists());

        let _ = fs::remove_dir_all(&tmp);
    }
}
