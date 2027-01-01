//! Times and places as the app writes them.

use chrono::{DateTime, Local, TimeZone};

pub fn local(ms: i64) -> DateTime<Local> {
    Local
        .timestamp_millis_opt(ms)
        .single()
        .unwrap_or_else(|| DateTime::UNIX_EPOCH.with_timezone(&Local))
}

/// `HH:MM`
pub fn clock(ms: i64) -> String {
    local(ms).format("%H:%M").to_string()
}

/// `HH:MM:SS`
pub fn exact_clock(ms: i64) -> String {
    local(ms).format("%H:%M:%S").to_string()
}

/// `YYYY-MM-DD`
pub fn date(ms: i64) -> String {
    local(ms).format("%Y-%m-%d").to_string()
}

/// `YYYY-MM-DD HH:MM`, as the report list has it.
pub fn minute(ms: i64) -> String {
    local(ms).format("%Y-%m-%d %H:%M").to_string()
}

/// `YYYY-MM-DD HH:MM:SS`
pub fn second(ms: i64) -> String {
    local(ms).format("%Y-%m-%d %H:%M:%S").to_string()
}

/// The place in a report's location: 「花蓮縣政府南南西方 30.2 公里
/// (位於花蓮縣近海)」 is 花蓮縣近海.
pub fn place(loc: &str) -> &str {
    let inside = loc
        .split_once("位於")
        .and_then(|(_, rest)| rest.rsplit_once(')'))
        .map(|(inside, _)| inside)
        .filter(|inside| !inside.is_empty());
    inside.unwrap_or(loc).split(' ').next().unwrap_or(loc)
}

#[cfg(test)]
mod tests {
    use super::place;

    #[test]
    fn a_location_is_its_place() {
        assert_eq!(
            place("花蓮縣政府南南西方 30.2 公里 (位於花蓮縣近海)"),
            "花蓮縣近海"
        );
        assert_eq!(place("臺灣東部海域"), "臺灣東部海域");
        assert_eq!(place("花蓮 30 公里"), "花蓮");
        assert_eq!(place(""), "");
    }
}
