//! CWA's intensity levels, 0 to 9: 0–4, 5弱, 5強, 6弱, 6強 and 7.

/// The labels, by level.
pub const LABELS: [&str; 10] = ["0", "1", "2", "3", "4", "5⁻", "5⁺", "6⁻", "6⁺", "7"];

/// The levels' colours, and what is written on them.
pub const COLORS: [u32; 10] = [
    0x202020, 0x003264, 0x0064c8, 0x1e9632, 0xffc800, 0xff9600, 0xff6400, 0xff0000, 0xc00000,
    0x9600c8,
];

/// Whether a level's colour is written on in black.
pub fn bright(level: u8) -> bool {
    matches!(level, 4..=6)
}

/// The long-period classes' colours, 1–4; there is no 0.
pub const LPGM_COLORS: [u32; 5] = [0x000000, 0x0040ff, 0xffe600, 0xff2800, 0xa50021];

/// CWA level for a measured intensity: rounded below 4.5, then one level per
/// half step — 5弱 from 4.5, 5強 from 5, 6弱 from 5.5, 6強 from 6 — and 7 from
/// 6.5. `i * 2` is exact, so the floor splits exactly on those bounds.
pub fn of(i: f64) -> u8 {
    if i < 0.0 {
        0
    } else if i < 4.5 {
        (i + 0.5).floor() as u8
    } else if i < 6.5 {
        ((i * 2.0).floor() - 4.0) as u8
    } else {
        9
    }
}

/// `5弱`, `5強`, `6弱`, `6強`, `7級`; the rest are `N級`.
pub fn name(level: i64) -> String {
    match level {
        5 => "5弱".into(),
        6 => "5強".into(),
        7 => "6弱".into(),
        8 => "6強".into(),
        9 => "7級".into(),
        n => format!("{n}級"),
    }
}

/// The label, or the number itself for one that is no level.
pub fn label(level: i64) -> String {
    usize::try_from(level)
        .ok()
        .and_then(|i| LABELS.get(i))
        .map_or_else(|| level.to_string(), |s| (*s).to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn levels_split_on_cwas_bounds() {
        let cases = [
            (-1.0, 0),
            (0.49, 0),
            (0.5, 1),
            (4.49, 4),
            (4.5, 5),
            (5.0, 6),
            (5.5, 7),
            (6.0, 8),
            (6.49, 8),
            (6.5, 9),
            (7.4, 9),
        ];
        for (i, want) in cases {
            assert_eq!(of(i), want, "{i}");
        }
        assert_eq!(
            (name(5), name(3), name(9)),
            ("5弱".into(), "3級".into(), "7級".into())
        );
        assert_eq!((label(6), label(-1)), ("5⁺".into(), "-1".into()));
    }
}
