//! Which updates a build sees: its channel, and what counts as newer in it.

use std::cmp::Ordering;

use tauri::AppHandle;
use tauri_plugin_updater::{UpdaterBuilder, UpdaterExt};

/// Where a snapshot looks for the next one: the snapshot channel, chosen at
/// runtime as tauri-plugin-updater's docs set channels up. `releases/latest` —
/// tauri.conf.json's endpoint, for a release — never points at a pre-release,
/// so the newest snapshot's latest.json is served as a static file on the web
/// build's Pages site (web.yml, release.yml).
const SNAPSHOT_MANIFEST: &str = "https://exptechtw.github.io/TREM-Lite/updater/snapshot.json";

/// A snapshot is stamped as a pre-release of the train it precedes.
pub fn is_snapshot(app: &AppHandle) -> bool {
    !app.package_info().version.pre.is_empty()
}

/// The updater for this build's channel: a snapshot follows snapshots
/// (SNAPSHOT_MANIFEST), a release follows releases.
pub fn updater(app: &AppHandle) -> Result<UpdaterBuilder, String> {
    let builder = app
        .updater_builder()
        .version_comparator(|current, remote| is_newer(&remote.version, &current));
    if !is_snapshot(app) {
        return Ok(builder);
    }
    let url = SNAPSHOT_MANIFEST.parse().map_err(|e| format!("{e}"))?;
    builder.endpoints(vec![url]).map_err(|e| e.to_string())
}

/// The updater's "is this newer?": semver's order, except between two
/// snapshots of one train (snapshot_order).
fn is_newer<V: PartialOrd + ToString>(remote: &V, current: &V) -> bool {
    match snapshot_order(&remote.to_string(), &current.to_string()) {
        Some(order) => order == Ordering::Greater,
        None => remote > current,
    }
}

/// Two snapshots of one train, in the order they were cut. Semver compares
/// their labels as text, which goes wrong past a week's 26th: `26w40aa` sorts
/// before `26w40z`, and would never be offered. A label is read as year, week,
/// then its letters — by count, then alphabetically. None when either is not a
/// snapshot or their trains differ: semver's order is right then.
fn snapshot_order(a: &str, b: &str) -> Option<Ordering> {
    let (train_a, key_a) = snapshot_key(a)?;
    let (train_b, key_b) = snapshot_key(b)?;
    (train_a == train_b).then(|| key_a.cmp(&key_b))
}

/// A snapshot label's place in line: year, week, letter count, letters.
type LabelKey<'a> = (u32, u32, usize, &'a str);

/// `26.1.0-26w40ab` → ("26.1.0", (26, 40, 2, "ab")).
fn snapshot_key(version: &str) -> Option<(&str, LabelKey<'_>)> {
    let version = version.split('+').next()?;
    let (train, label) = version.split_once('-')?;
    let (year, rest) = label.split_once('w')?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let (week, letters) = rest.split_at(digits);
    if year.len() != 2 || week.is_empty() || letters.is_empty() {
        return None;
    }
    if !letters.bytes().all(|b| b.is_ascii_lowercase()) {
        return None;
    }
    let year = year.parse().ok()?;
    let week = week.parse().ok()?;
    Some((train, (year, week, letters.len(), letters)))
}

#[cfg(test)]
mod tests {
    use super::snapshot_order;
    use std::cmp::Ordering::{Greater, Less};

    /// `a` is the later of two snapshots, whichever way round they are asked.
    fn later(a: &str, b: &str) -> bool {
        snapshot_order(a, b) == Some(Greater) && snapshot_order(b, a) == Some(Less)
    }

    #[test]
    fn snapshots_of_a_train_follow_their_labels() {
        assert!(later("26.1.0-26w40b", "26.1.0-26w40a"));
        assert!(later("26.1.0-26w41a", "26.1.0-26w40p"));
    }

    #[test]
    fn the_27th_snapshot_of_a_week_follows_the_26th() {
        assert!(later("26.1.0-26w40aa", "26.1.0-26w40z"));
        assert!(later("26.1.0-26w40ab", "26.1.0-26w40aa"));
    }

    #[test]
    fn anything_else_is_left_to_semver() {
        assert_eq!(snapshot_order("26.2.0-26w45a", "26.1.0-26w44z"), None);
        assert_eq!(snapshot_order("26.1.0", "26.1.0-26w40a"), None);
        assert_eq!(snapshot_order("26.1.0-rc.1", "26.1.0-26w40a"), None);
    }
}
