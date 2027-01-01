//! Lists kept from one run to the next, so a cold start has something to show
//! before the network answers. Losing one only costs that.

use std::path::PathBuf;

use serde::de::DeserializeOwned;
use serde::Serialize;

use crate::{paths, rt};

fn file(name: &str) -> Option<PathBuf> {
    Some(paths::cache().ok()?.join(format!("{name}.json")))
}

pub fn load<T: DeserializeOwned>(name: &str) -> Option<T> {
    serde_json::from_slice(&std::fs::read(file(name)?).ok()?).ok()
}

/// Writes it off this thread, whole or not at all.
pub fn save(name: &'static str, value: &impl Serialize) {
    let (Some(path), Ok(json)) = (file(name), serde_json::to_vec(value)) else {
        return;
    };
    rt::spawn_blocking(move || {
        let part = path.with_extension("json.part");
        let written = std::fs::create_dir_all(path.parent().unwrap_or(&path))
            .and_then(|()| std::fs::write(&part, json))
            .and_then(|()| std::fs::rename(&part, &path));
        if let Err(e) = written {
            log::debug!(target: "data", "{name} 存不進快取：{e}");
        }
    });
}
