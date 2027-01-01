//! For failures that can recur many times a second: each is logged once a
//! minute, with how often it came meanwhile.

use std::collections::HashMap;
use std::time::{Duration, Instant};

const REPEAT: Duration = Duration::from_secs(60);

#[derive(Default)]
pub struct Repeats(HashMap<String, (Instant, u32)>);

impl Repeats {
    /// What to add to the line for this failure, or `None` when it is not to
    /// be logged now. Two failures are the same when `what` is.
    pub fn again(&mut self, what: &str) -> Option<String> {
        let now = Instant::now();
        if let Some((at, times)) = self.0.get_mut(what) {
            if now - *at < REPEAT {
                *times += 1;
                return None;
            }
        }
        let before = self.0.insert(what.to_string(), (now, 0));
        Some(match before {
            Some((_, times)) if times > 0 => {
                format!("（前 {}s 又發生 {times} 次）", REPEAT.as_secs())
            }
            _ => String::new(),
        })
    }
}
