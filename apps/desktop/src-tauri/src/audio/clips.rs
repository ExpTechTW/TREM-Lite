//! The bundled clips, and the rules that go with each.

use std::io::Cursor;

use rodio::Decoder;

/// The 11 bundled clips, embedded straight into the binary (~245 KB total).
fn sound_bytes(name: &str) -> Option<&'static [u8]> {
    let bytes: &'static [u8] = match name {
        "ALERT" => include_bytes!("../../../../../packages/core/static/audio/ALERT.mp3"),
        "EEW" => include_bytes!("../../../../../packages/core/static/audio/EEW.mp3"),
        "UPDATE" => include_bytes!("../../../../../packages/core/static/audio/UPDATE.mp3"),
        "PGA1" => include_bytes!("../../../../../packages/core/static/audio/PGA1.mp3"),
        "PGA2" => include_bytes!("../../../../../packages/core/static/audio/PGA2.mp3"),
        "SHINDO0" => include_bytes!("../../../../../packages/core/static/audio/SHINDO0.mp3"),
        "SHINDO1" => include_bytes!("../../../../../packages/core/static/audio/SHINDO1.mp3"),
        "SHINDO2" => include_bytes!("../../../../../packages/core/static/audio/SHINDO2.mp3"),
        "INTENSITY" => include_bytes!("../../../../../packages/core/static/audio/INTENSITY.mp3"),
        "REPORT" => include_bytes!("../../../../../packages/core/static/audio/REPORT.mp3"),
        "TSUNAMI" => include_bytes!("../../../../../packages/core/static/audio/TSUNAMI.mp3"),
        _ => return None,
    };
    Some(bytes)
}

/// Per-clip volume (mirrors constant.js overrides).
pub fn volume_for(name: &str) -> f32 {
    match name {
        "SHINDO0" => 0.4,
        "UPDATE" => 0.2,
        _ => 1.0,
    }
}

/// Which pending clips a newly enqueued clip evicts from its queue.
/// Mirrors `priorityRules` in audio.js:104-116.
pub fn preempts(sound: &str) -> &'static [&'static str] {
    match sound {
        "PGA2" => &["PGA1", "PGA0"],
        "PGA1" => &["PGA0"],
        "SHINDO2" => &["SHINDO1", "SHINDO0"],
        "SHINDO1" => &["SHINDO0"],
        "ALERT" => &["EEW"],
        _ => &[],
    }
}

/// `None` for a name that is not bundled.
pub fn decode(sound: &str) -> Option<Decoder<Cursor<&'static [u8]>>> {
    let bytes = sound_bytes(sound)?;
    Decoder::new(Cursor::new(bytes)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn volumes_match_source() {
        assert_eq!(volume_for("SHINDO0"), 0.4);
        assert_eq!(volume_for("UPDATE"), 0.2);
        assert_eq!(volume_for("ALERT"), 1.0);
    }

    #[test]
    fn every_sound_decodes() {
        for name in [
            "ALERT",
            "EEW",
            "UPDATE",
            "PGA1",
            "PGA2",
            "SHINDO0",
            "SHINDO1",
            "SHINDO2",
            "INTENSITY",
            "REPORT",
            "TSUNAMI",
        ] {
            assert!(decode(name).is_some(), "failed to decode {name}");
        }
    }
}
