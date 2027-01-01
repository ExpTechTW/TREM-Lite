//! 檔案日誌：`{app_data_dir}/logs/YYYY/MM/DD/HH.log`，格式、歸檔與壓縮照 trem-monitor。
//!
//! 每行 `[HH:MM:SS.mmm][LEVEL][target]: 訊息`——到毫秒，因為連線、問候、交接與
//! 一則預警的收到、發布、播音常在同一秒內接連發生。每小時換一個檔，開檔控制代碼留到跨小時
//! 才換，不必每行開關檔案。已經過去的小時壓成 `.log.gz`，超過 7 天的日期目錄整個
//! 刪掉；啟動時做一次，之後每小時再做——這個 app 會連續跑好幾天不重啟，只在啟動
//! 時整理等於沒整理。
//!
//! 用標準的 `log` 門面（`log::info!` 等），writer 自己寫：tauri-plugin-log 能滾轉，
//! 但檔名是平的，做不出按日期分層的目錄。網頁版沒有檔案系統，同樣的格式與規則改存
//! localStorage（packages/core/src/lib/logger/logStore.ts）。
//!
//! 寫入的等級：本程式到 DEBUG，相依套件到 INFO。

mod archive;
mod file_logger;
mod repeats;

use std::fs;
use std::path::PathBuf;
use std::time::Duration;

use log::LevelFilter;

use crate::paths;
use file_logger::FileLogger;
pub use repeats::Repeats;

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

fn root() -> Result<PathBuf, String> {
    paths::data()
        .map(|d| d.join("logs"))
        .map_err(|e| format!("找不到資料目錄：{e}"))
}

/// 掛上檔案日誌與 panic 記錄，並開始定期整理。在啟動時最先呼叫：
/// 在它之前的 `log::…!` 不會留下任何東西。
pub fn init() {
    let Ok(root) = root() else {
        return;
    };
    if fs::create_dir_all(&root).is_err() {
        return;
    }

    let logger: &'static FileLogger = Box::leak(Box::new(FileLogger::new(root.clone())));
    match log::set_logger(logger) {
        Ok(()) => log::set_max_level(LevelFilter::Debug),
        Err(e) => eprintln!(
            "日誌：已經有別的 logger，日誌不會寫進 {}：{e}",
            root.display()
        ),
    }

    log_panics();
    archive::remove_old_plugin_logs();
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

/// 用系統檔案總管開啟日誌資料夾。
pub fn open_folder() -> Result<(), String> {
    let dir = root()?;
    fs::create_dir_all(&dir).map_err(|e| format!("建立 {} 失敗：{e}", dir.display()))?;
    log::info!(target: "logging", "開啟日誌資料夾 {}", dir.display());
    open::that_detached(&dir).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn durations_and_sizes_read_as_trem_monitors() {
        let dur = |ms| fmt_dur(Duration::from_millis(ms));
        assert_eq!(dur(850), "850ms");
        assert_eq!(dur(1_200), "1.2s");
        assert_eq!(dur(185_000), "3m05s");
        assert_eq!(dur(7_800_000), "2h10m");
        assert_eq!(fmt_bytes(512), "512 B");
        assert_eq!(fmt_bytes(1_229), "1.2 KB");
        assert_eq!(fmt_bytes(3_565_158), "3.4 MB");
    }
}
