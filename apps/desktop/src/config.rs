//! The settings: `config.yml` in the app's config directory.
//!
//! The bundled `default.yml` is the template; when its `ver` is newer than the
//! user's, the user's values are merged onto the new defaults (schema
//! migration) and the file is rewritten. Kept as YAML values rather than a
//! struct, so a key this version does not know survives a save.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, RwLock};

use serde_yaml::{Mapping, Value};

use crate::paths;

const DEFAULT_YML: &str = include_str!("../default.yml");

/// What the map shows while no earthquake holds it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum IdleMap {
    /// The latest earthquake report.
    Report,
    /// The live station dots.
    Rts,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Config(Value);

impl Default for Config {
    fn default() -> Self {
        Self(serde_yaml::from_str(DEFAULT_YML).expect("bundled default.yml is invalid"))
            .normalized()
    }
}

impl Config {
    /// Fills in what older files lack. Anything other than the live-station
    /// choice stays on the report, which is what those files already showed,
    /// and picture-in-picture stays available. Not written back here: the next
    /// save persists it.
    fn normalized(mut self) -> Self {
        if self.idle_map() == IdleMap::Report {
            self.set_idle_map(IdleMap::Report);
        }
        let boxes = self.check_boxes();
        if boxes.get("show-pip").and_then(Value::as_bool).is_none() {
            boxes.insert("show-pip".into(), true.into());
        }
        self
    }

    fn map(&mut self) -> &mut Mapping {
        if !self.0.is_mapping() {
            self.0 = Value::Mapping(Mapping::new());
        }
        self.0.as_mapping_mut().expect("made a mapping above")
    }

    fn check_boxes(&mut self) -> &mut Mapping {
        let entry = self.map().entry("check-box".into()).or_insert(Value::Null);
        if !entry.is_mapping() {
            *entry = Value::Mapping(Mapping::new());
        }
        entry.as_mapping_mut().expect("made a mapping above")
    }

    /// One `check-box` switch, `None` when the file does not have it.
    pub fn switch(&self, key: &str) -> Option<bool> {
        self.0.get("check-box")?.get(key)?.as_bool()
    }

    /// One `check-box` switch; one the file does not have is off.
    pub fn on(&self, key: &str) -> bool {
        self.switch(key).unwrap_or(false)
    }

    pub fn set_switch(&mut self, key: &str, on: bool) {
        self.check_boxes().insert(key.into(), on.into());
    }

    /// The station whose reading the window shows. An id of digits only is a
    /// number in YAML.
    pub fn station(&self) -> String {
        match self.0.get("realtime-station-id") {
            Some(Value::String(id)) => id.clone(),
            Some(Value::Number(id)) => id.to_string(),
            _ => String::new(),
        }
    }

    pub fn set_station(&mut self, id: &str) {
        self.map().insert("realtime-station-id".into(), id.into());
    }

    pub fn idle_map(&self) -> IdleMap {
        match self.0.get("idle-map").and_then(Value::as_str) {
            Some("rts") => IdleMap::Rts,
            _ => IdleMap::Report,
        }
    }

    pub fn set_idle_map(&mut self, idle: IdleMap) {
        let name = match idle {
            IdleMap::Report => "report",
            IdleMap::Rts => "rts",
        };
        self.map().insert("idle-map".into(), name.into());
    }

    /// `{ a: { b: 1 } }` → `{ "a.b": "1" }`, for the log.
    fn flat(&self) -> BTreeMap<String, String> {
        fn walk(value: &Value, prefix: &str, out: &mut BTreeMap<String, String>) {
            match value {
                Value::Mapping(map) => {
                    for (k, v) in map {
                        let k = k.as_str().unwrap_or("?");
                        let key = if prefix.is_empty() {
                            k.to_string()
                        } else {
                            format!("{prefix}.{k}")
                        };
                        walk(v, &key, out);
                    }
                }
                other => {
                    out.insert(
                        prefix.to_string(),
                        serde_json::to_string(other).unwrap_or_default(),
                    );
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(&self.0, "", &mut out);
        out
    }

    /// The whole of it in a line, for the log at startup and on a reset.
    fn describe(&self) -> String {
        let pairs: Vec<_> = self
            .flat()
            .iter()
            .map(|(k, v)| format!("{k}={v}"))
            .collect();
        pairs.join(" ")
    }
}

/// 每個改了的設定一段：`鍵：舊 → 新`。
fn changes(before: &Config, after: &Config) -> Vec<String> {
    let (a, b) = (before.flat(), after.flat());
    let mut keys: Vec<&String> = a.keys().chain(b.keys()).collect();
    keys.sort();
    keys.dedup();
    let show = |v: Option<&String>| v.map_or("undefined".to_string(), String::clone);
    keys.into_iter()
        .filter(|k| a.get(*k) != b.get(*k))
        .map(|k| format!("{k}：{} → {}", show(a.get(k)), show(b.get(k))))
        .collect()
}

static CURRENT: RwLock<Option<Arc<Config>>> = RwLock::new(None);

/// The settings as last loaded or saved; the defaults before that.
pub fn get() -> Arc<Config> {
    let current = CURRENT.read().unwrap_or_else(|e| e.into_inner()).clone();
    current.unwrap_or_else(|| {
        let config = Arc::new(Config::default());
        put(config.clone());
        config
    })
}

fn put(config: Arc<Config>) {
    *CURRENT.write().unwrap_or_else(|e| e.into_inner()) = Some(config);
}

/// Reads the file, creating it when there is none. A file that cannot be read
/// is left as it is, and the defaults are used for this run.
pub fn load() -> Arc<Config> {
    let config = match read() {
        Ok(config) => config,
        Err(e) => {
            log::error!("設定載入失敗，改用預設值：{e}");
            Config::default()
        }
    };
    log::info!("載入設定：{}", config.describe());
    let config = Arc::new(config);
    put(config.clone());
    config
}

/// Makes `next` the settings and writes the file. Whether anything changed.
pub fn save(next: Config) -> bool {
    let next = next.normalized();
    let diff = changes(&get(), &next);
    if diff.is_empty() {
        return false;
    }
    log::info!("設定變更：{}", diff.join("；"));
    if let Err(e) = write(&next) {
        log::error!("設定沒有存下來，只在這次執行有效：{e}");
    }
    put(Arc::new(next));
    true
}

/// Back to the bundled defaults, comments and all.
pub fn reset() {
    let config = Config::default();
    log::info!("所有設定還原為預設值：{}", config.describe());
    let written = path().and_then(|p| std::fs::write(p, DEFAULT_YML).map_err(|e| e.to_string()));
    if let Err(e) = written {
        log::error!("預設值寫不進設定檔：{e}");
    }
    put(Arc::new(config));
}

fn path() -> Result<PathBuf, String> {
    let dir = paths::config()?;
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("config.yml"))
}

fn read() -> Result<Config, String> {
    let path = path()?;
    if !path.exists() {
        log::info!("沒有設定檔，用預設值建立 {}", path.display());
        std::fs::write(&path, DEFAULT_YML).map_err(|e| e.to_string())?;
        return Ok(Config::default());
    }
    let raw = std::fs::read_to_string(&path)
        .map_err(|e| format!("讀不到設定檔 {}：{e}", path.display()))?;
    let user: Value = serde_yaml::from_str(&raw)
        .map_err(|e| format!("設定檔 {} 不是合法的 YAML：{e}", path.display()))?;

    let (config, migrated) = migrate(user);
    if let Some((from, to)) = migrated {
        log::info!("設定檔格式 {from} → {to}：舊檔備份成 .yml.backup，補上新的預設項目");
        let _ = std::fs::write(path.with_extension("yml.backup"), &raw);
        write(&config)?;
    }
    Ok(config.normalized())
}

fn write(config: &Config) -> Result<(), String> {
    let path = path()?;
    let text = serde_yaml::to_string(&config.0).map_err(|e| e.to_string())?;
    // Written beside and renamed: a crash mid-write must not lose the settings.
    let part = path.with_extension("yml.part");
    std::fs::write(&part, text)
        .and_then(|()| std::fs::rename(&part, &path))
        .map_err(|e| format!("寫不進設定檔 {}：{e}", path.display()))?;
    log::debug!("設定已寫入 {}", path.display());
    Ok(())
}

/// The user's settings on the bundled schema, and the versions it went between
/// if that is newer than theirs.
fn migrate(mut user: Value) -> (Config, Option<(i64, i64)>) {
    let defaults: Value =
        serde_yaml::from_str(DEFAULT_YML).expect("bundled default.yml is invalid");
    let (from, to) = (version_of(&user), version_of(&defaults));
    if to <= from {
        return (Config(user), None);
    }
    merge_defaults(&mut user, &defaults);
    let mut config = Config(user);
    config.map().insert("ver".into(), to.into());
    (config, Some((from, to)))
}

fn version_of(v: &Value) -> i64 {
    v.get("ver").and_then(Value::as_i64).unwrap_or(0)
}

/// Fill any keys present in `defaults` but missing in `user`. Existing user
/// values win; new default keys are added.
fn merge_defaults(user: &mut Value, defaults: &Value) {
    if let (Value::Mapping(user), Value::Mapping(defaults)) = (user, defaults) {
        for (key, default) in defaults {
            match user.get_mut(key) {
                Some(value) => merge_defaults(value, default),
                None => {
                    user.insert(key.clone(), default.clone());
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn yaml(text: &str) -> Value {
        serde_yaml::from_str(text).unwrap()
    }

    #[test]
    fn an_older_file_keeps_its_values_and_gains_the_new_keys() {
        let old = "ver: 1\nrealtime-station-id: 11336952\ncheck-box:\n  other-tts: false\n";
        let (config, migrated) = migrate(yaml(old));
        assert!(migrated.is_some_and(|(from, to)| from == 1 && to >= 10));
        assert!(!config.on("other-tts"));
        assert!(config.on("sound-effects-EEW"));
        assert_eq!(
            config.station(),
            "11336952",
            "an all-digit id is a number in YAML"
        );
    }

    #[test]
    fn a_missing_idle_map_or_pip_reads_as_before_they_existed() {
        let config = Config(yaml("ver: 99\ncheck-box: {}\n")).normalized();
        assert_eq!(config.idle_map(), IdleMap::Report);
        assert!(config.on("show-pip"));
        assert_eq!(config.switch("update-show-window"), None);
    }

    #[test]
    fn a_change_names_the_key_and_both_values() {
        let before = Config::default();
        let mut after = before.clone();
        after.set_switch("other-tts", false);
        after.set_idle_map(IdleMap::Rts);
        assert_eq!(
            changes(&before, &after),
            [
                "check-box.other-tts：true → false",
                "idle-map：\"report\" → \"rts\""
            ]
        );
    }

    #[test]
    fn an_unknown_key_survives() {
        let (mut config, _) = migrate(yaml("ver: 99\nfrom-the-future: 3\n"));
        config.set_switch("other-tts", true);
        assert!(serde_yaml::to_string(&config.0)
            .unwrap()
            .contains("from-the-future: 3"));
    }
}
