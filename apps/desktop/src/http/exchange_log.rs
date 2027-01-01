//! The log line each exchange leaves.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use super::answer::Fetched;
use super::lock;
use crate::logging::{fmt_bytes, fmt_dur};

const MAP_SUMMARY_EVERY: Duration = Duration::from_secs(60);

struct MapStats {
    n: u64,
    cached: u64,
    failed: u64,
    bytes: u64,
    since: Option<Instant>,
}

impl MapStats {
    const fn starting(since: Option<Instant>) -> Self {
        Self {
            n: 0,
            cached: 0,
            failed: 0,
            bytes: 0,
            since,
        }
    }
}

static MAP_STATS: Mutex<MapStats> = Mutex::new(MapStats::starting(None));

/// One line per API request; map assets add to the minute's count instead.
pub fn log_exchange(method: &str, url: &str, took: Duration, result: &Result<Fetched, String>) {
    if is_map_asset(url) {
        return count_map_asset(result);
    }
    match result {
        Ok(f) => {
            let level = if f.stale || f.status >= 400 {
                log::Level::Warn
            } else {
                log::Level::Debug
            };
            log::log!(
                level,
                "{method} {url} → {}（{}，{}，{}）",
                f.status,
                f.via,
                fmt_dur(took),
                fmt_bytes(f.body.len() as u64)
            );
        }
        Err(e) => log::warn!("{method} {url} 失敗（{}）：{e}", fmt_dur(took)),
    }
}

/// Map tiles, terrain and glyphs: hundreds a pan, so counted, not listed.
fn is_map_asset(url: &str) -> bool {
    url.contains("/api/v1/map/tiles/")
        || url.contains("/api/v1/map/terrain/")
        || url.contains("map-assets/")
}

fn count_map_asset(result: &Result<Fetched, String>) {
    let mut stats = lock(&MAP_STATS);
    let since = *stats.since.get_or_insert_with(Instant::now);
    stats.n += 1;
    match result {
        Ok(f) => {
            stats.bytes += f.body.len() as u64;
            stats.cached += u64::from(f.from_cache);
            stats.failed += u64::from(!f.ok());
        }
        Err(_) => stats.failed += 1,
    }
    if since.elapsed() >= MAP_SUMMARY_EVERY {
        log::debug!(
            "地圖圖資 {} 內 {} 個（本機副本 {}，失敗 {}，{}）",
            fmt_dur(since.elapsed()),
            stats.n,
            stats.cached,
            stats.failed,
            fmt_bytes(stats.bytes)
        );
        *stats = MapStats::starting(Some(Instant::now()));
    }
}
