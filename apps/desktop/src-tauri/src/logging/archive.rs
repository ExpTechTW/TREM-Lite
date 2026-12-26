//! 過去的日誌：封存的小時壓起來，過期的日期目錄刪掉。

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, Local, NaiveDate};
use flate2::write::GzEncoder;
use flate2::Compression;
use tauri::{AppHandle, Manager};

/// 保留天數。超過就整個日期目錄刪掉。
const KEEP_DAYS: i64 = 7;
/// 清理與壓縮的間隔。掃的是幾個目錄名，成本極低。
const PRUNE_INTERVAL: Duration = Duration::from_secs(3600);

/// 舊版（tauri-plugin-log）寫在 app log 目錄的 `trem-lite*.log`。那裡不會再有新的
/// 內容，也就沒有別人會清：照舊版的規則，超過 7 天的刪掉，更新前幾天的日誌留到
/// 自然過期。
pub fn remove_old_plugin_logs(app: &AppHandle) {
    let Ok(dir) = app.path().app_log_dir() else {
        return;
    };
    let Ok(entries) = fs::read_dir(&dir) else {
        return;
    };
    let cutoff = Duration::from_secs(KEEP_DAYS as u64 * 24 * 60 * 60);
    let mut removed = 0;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > cutoff);
        if name.starts_with("trem-lite")
            && name.contains(".log")
            && old
            && fs::remove_file(entry.path()).is_ok()
        {
            removed += 1;
        }
    }
    if removed > 0 {
        log::info!(target: "logging", "清掉 {removed} 個超過 7 天的舊版日誌檔（{}）", dir.display());
    }
}

/// 啟動先做一次，之後每小時再做：清掉過期的，順便把封存的壓起來。
///
/// 檔案 I/O 全部丟到 blocking 執行緒——壓縮一整天的日誌可能要掃上百個檔案，
/// 卡在 async runtime 的工作執行緒上會連帶拖慢 SSE 與 HTTP。
pub fn spawn_prune(root: PathBuf) {
    tauri::async_runtime::spawn(async move {
        loop {
            let dir = root.clone();
            let done = tauri::async_runtime::spawn_blocking(move || {
                let now = Local::now();
                (prune(&dir, now), compress_closed(&dir, now))
            })
            .await;

            if let Ok((removed, zipped)) = done {
                if removed > 0 {
                    log::info!(target: "logging", "清掉 {removed} 天份的舊日誌");
                }
                if zipped > 0 {
                    log::info!(target: "logging", "壓縮 {zipped} 個已封存的日誌");
                }
            }
            tokio::time::sleep(PRUNE_INTERVAL).await;
        }
    });
}

/// 把「不會再被寫入」的日誌壓成 .log.gz。
///
/// 只碰早於當前小時的檔案——當前這個小時的還開著控制代碼、隨時會續寫，
/// 壓了會遺失後面的內容。壓完才刪原檔，中途失敗最多留下一個 .gz 沒接上。
fn compress_closed(root: &Path, now: DateTime<Local>) -> usize {
    let current = now.format("%Y/%m/%d/%H.log").to_string();
    let mut count = 0;

    for path in log_files(root) {
        let Some(rel) = path.strip_prefix(root).ok().and_then(|p| p.to_str()) else {
            continue;
        };
        if rel.replace('\\', "/") == current {
            continue;
        }

        let gz = path.with_extension("log.gz");
        if gz.exists() {
            continue;
        }
        if gzip_file(&path, &gz).is_ok() && fs::remove_file(&path).is_ok() {
            count += 1;
        }
    }
    count
}

fn gzip_file(src: &Path, dst: &Path) -> std::io::Result<()> {
    let raw = fs::read(src)?;
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    enc.write_all(&raw)?;
    fs::write(dst, enc.finish()?)
}

/// 目錄裡的項目；讀不到的目錄當作空的。
fn entries(dir: &Path) -> impl Iterator<Item = PathBuf> {
    fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .map(|entry| entry.path())
}

/// 走 YYYY/MM/DD 三層找出所有 .log
fn log_files(root: &Path) -> Vec<PathBuf> {
    entries(root)
        .flat_map(|year| entries(&year))
        .flat_map(|month| entries(&month))
        .flat_map(|day| entries(&day))
        .filter(|file| file.extension().is_some_and(|e| e == "log"))
        .collect()
}

/// 刪掉 7 天前的日期目錄。整個目錄刪掉，所以 .log 與 .log.gz 一起走。
///
/// 走 YYYY/MM/DD 三層比對日期，不靠檔案的 mtime——
/// 備份還原或搬移檔案都會把 mtime 弄亂。
fn prune(root: &Path, now: DateTime<Local>) -> usize {
    let cutoff = now.date_naive() - chrono::Duration::days(KEEP_DAYS);
    let mut removed = 0;

    for year in entries(root) {
        let Some(y) = parse_dir(&year) else {
            continue;
        };
        for month in entries(&year) {
            let Some(m) = parse_dir(&month) else {
                continue;
            };
            for day in entries(&month) {
                let date =
                    parse_dir(&day).and_then(|d| NaiveDate::from_ymd_opt(y, m as u32, d as u32));
                if date.is_some_and(|date| date < cutoff) && fs::remove_dir_all(&day).is_ok() {
                    removed += 1;
                }
            }
            // 月份空了就一起收掉，不要留一堆空目錄
            let _ = fs::remove_dir(&month);
        }
        let _ = fs::remove_dir(&year);
    }
    removed
}

fn parse_dir(path: &Path) -> Option<i32> {
    path.file_name()?.to_str()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    fn day_dir(root: &Path, y: i32, m: u32, d: u32) -> PathBuf {
        root.join(format!("{y:04}"))
            .join(format!("{m:02}"))
            .join(format!("{d:02}"))
    }

    fn write_log(root: &Path, y: i32, m: u32, d: u32, h: u32, body: &str) -> PathBuf {
        let dir = day_dir(root, y, m, d);
        fs::create_dir_all(&dir).unwrap();
        let path = dir.join(format!("{h:02}.log"));
        fs::write(&path, body).unwrap();
        path
    }

    fn touch(root: &Path, y: i32, m: u32, d: u32) {
        write_log(root, y, m, d, 12, "x");
    }

    fn exists(root: &Path, y: i32, m: u32, d: u32) -> bool {
        day_dir(root, y, m, d).exists()
    }

    #[test]
    fn prune_keeps_the_last_seven_days_and_drops_older() {
        let tmp = std::env::temp_dir().join(format!("trem-lite-log-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let now = Local.with_ymd_and_hms(2026, 7, 29, 15, 0, 0).unwrap();

        touch(&tmp, 2026, 7, 29); // 今天
        touch(&tmp, 2026, 7, 23); // 6 天前，保留
        touch(&tmp, 2026, 7, 22); // 7 天前，正好在界線上
        touch(&tmp, 2026, 7, 21); // 8 天前，刪
        touch(&tmp, 2026, 6, 30); // 上個月，刪

        prune(&tmp, now);

        assert!(exists(&tmp, 2026, 7, 29), "今天要留著");
        assert!(exists(&tmp, 2026, 7, 23), "6 天前要留著");
        assert!(exists(&tmp, 2026, 7, 22), "界線上那天要留著");
        assert!(!exists(&tmp, 2026, 7, 21), "8 天前該刪");
        assert!(!exists(&tmp, 2026, 6, 30), "上個月該刪");

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn prune_ignores_unexpected_names() {
        let tmp = std::env::temp_dir().join(format!("trem-lite-log-junk-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("readme")).unwrap();
        fs::write(tmp.join("stray.txt"), "x").unwrap();

        // 不該 panic，也不該把不認得的東西刪掉
        prune(&tmp, Local.with_ymd_and_hms(2026, 7, 29, 0, 0, 0).unwrap());
        assert!(tmp.join("readme").exists());
        assert!(tmp.join("stray.txt").exists());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn closed_hours_are_compressed_and_the_current_one_is_not() {
        let tmp = std::env::temp_dir().join(format!("trem-lite-gz-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let now = Local.with_ymd_and_hms(2026, 7, 29, 15, 30, 0).unwrap();

        let current = write_log(&tmp, 2026, 7, 29, 15, "現在\n");
        let earlier = write_log(
            &tmp,
            2026,
            7,
            29,
            14,
            "[14:00:00][INFO][x]: 舊的\n".repeat(50).as_str(),
        );
        let yesterday = write_log(&tmp, 2026, 7, 28, 23, "昨天\n");

        assert_eq!(compress_closed(&tmp, now), 2, "只有兩個封存的小時該被壓");
        assert!(current.exists(), "當前小時的檔案還開著，不能動");
        assert!(!current.with_extension("log.gz").exists());
        assert!(!earlier.exists(), "壓完要刪原檔");
        assert!(earlier.with_extension("log.gz").exists());
        assert!(!yesterday.exists());
        assert!(yesterday.with_extension("log.gz").exists());

        // 內容要能還原
        let gz = fs::read(earlier.with_extension("log.gz")).unwrap();
        let mut out = Vec::new();
        std::io::copy(&mut flate2::read::GzDecoder::new(&gz[..]), &mut out).unwrap();
        assert_eq!(String::from_utf8(out).unwrap().lines().count(), 50);
        // 而且真的變小了
        assert!(gz.len() < 50 * 24, "壓縮後 {} bytes 沒有比較小", gz.len());

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn already_compressed_files_are_left_alone() {
        let tmp = std::env::temp_dir().join(format!("trem-lite-gz2-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        let now = Local.with_ymd_and_hms(2026, 7, 29, 15, 0, 0).unwrap();
        write_log(&tmp, 2026, 7, 29, 10, "a\n");

        assert_eq!(compress_closed(&tmp, now), 1);
        // 第二次跑不該重做，也不該把 .gz 再壓一次
        assert_eq!(compress_closed(&tmp, now), 0);

        let _ = fs::remove_dir_all(&tmp);
    }
}
