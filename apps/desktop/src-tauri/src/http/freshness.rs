//! Which response headers are kept, and how long a stored copy counts as fresh
//! by them.

use std::collections::HashMap;

use tauri_plugin_http::reqwest::header::HeaderMap;

use super::cache::CacheEntry;

/// Response headers worth carrying back to the renderer / storing. Keeping the
/// set small stops per-connection noise (`set-cookie`, `date`, `server`, …)
/// from bloating every cache row.
///
/// Content-Encoding/Length are left out on purpose: they describe the wire
/// form reqwest already undid, and passing them on would make the renderer
/// think the bytes are compressed.
const KEPT_HEADERS: &[&str] = &[
    "content-type",
    "etag",
    "last-modified",
    "cache-control",
    "age",
];

pub fn kept_headers(headers: &HeaderMap) -> HashMap<String, String> {
    KEPT_HEADERS
        .iter()
        .filter_map(|&name| {
            let text = headers.get(name)?.to_str().ok()?;
            Some((name.to_string(), text.to_string()))
        })
        .collect()
}

/// `max-age` from a stored Cache-Control, in ms. Zero without one, or when the
/// server asks for every use to be checked (`no-cache`, `no-store`).
fn server_max_age_ms(headers: &HashMap<String, String>) -> u64 {
    let Some(cc) = headers.get("cache-control") else {
        return 0;
    };
    let mut max_age: u64 = 0;
    for directive in cc.split(',').map(|d| d.trim().to_ascii_lowercase()) {
        if directive == "no-cache" || directive == "no-store" {
            return 0;
        }
        if let Some(value) = directive.strip_prefix("max-age=") {
            max_age = value.trim_matches('"').parse().unwrap_or(0);
        }
    }
    max_age.saturating_mul(1000)
}

/// Whether `entry` may be served as it is: its age — upstream caches' `Age`
/// when it was stored, plus the time since — within the longer of the
/// caller's `max_age_ms` and the server's `max-age`. A row stored "in the
/// future" (the clock went back) is not trusted to be fresh.
pub fn fresh(entry: &CacheEntry, max_age_ms: Option<u64>, now: i64) -> bool {
    let lifetime = max_age_ms
        .unwrap_or(0)
        .max(server_max_age_ms(&entry.headers));
    let upstream = entry
        .headers
        .get("age")
        .and_then(|a| a.trim().parse::<u64>().ok())
        .unwrap_or(0);
    let resident = u64::try_from(now - entry.stored_at).unwrap_or(u64::MAX);
    upstream.saturating_mul(1000).saturating_add(resident) < lifetime
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(headers: &[(&str, &str)], stored_at: i64) -> CacheEntry {
        CacheEntry {
            status: 200,
            etag: None,
            last_modified: None,
            headers: headers
                .iter()
                .map(|(k, v)| (k.to_string(), v.to_string()))
                .collect(),
            body_gz: Vec::new(),
            stored_at,
        }
    }

    #[test]
    fn a_stored_copy_is_fresh_for_the_longer_of_the_two_lifetimes() {
        let now = 1_000_000_000;
        let min = 60_000;
        // The caller's hint alone: tiles sent no-store.
        let tile = entry(&[("cache-control", "no-store")], now - 5 * min);
        assert!(fresh(&tile, Some(10 * min as u64), now));
        assert!(!fresh(&tile, Some(4 * min as u64), now));
        assert!(!fresh(&tile, None, now));
        // The server's max-age alone, less what upstream caches had used.
        let glyph = entry(
            &[("cache-control", "public, max-age=600"), ("age", "240")],
            now - 5 * min,
        );
        assert!(fresh(&glyph, None, now)); // 240 s + 300 s < 600 s
        let older = entry(
            &[("cache-control", "public, max-age=600"), ("age", "240")],
            now - 7 * min,
        );
        assert!(!fresh(&older, None, now)); // 240 s + 420 s ≥ 600 s
    }

    #[test]
    fn nothing_without_a_lifetime_is_fresh() {
        let now = 1_000_000_000;
        for cc in ["no-cache, max-age=600", "max-age=600, no-store", ""] {
            assert!(
                !fresh(&entry(&[("cache-control", cc)], now - 1), None, now),
                "{cc}"
            );
        }
        assert!(!fresh(&entry(&[], now), None, now));
        // A clock that went backwards does not make anything fresher.
        assert!(!fresh(&entry(&[], now + 5_000), Some(1_000), now));
    }
}
