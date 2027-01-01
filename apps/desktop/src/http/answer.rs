//! What a request came to.

use std::sync::Arc;

/// A finished exchange, as every caller of a single flight receives it.
#[derive(Clone)]
pub struct Fetched {
    pub status: u16,
    pub body: Arc<Vec<u8>>,
    /// Body came from SQLite rather than the wire (304 replay, or stale-on-error).
    pub from_cache: bool,
    /// Served despite a failed/absent revalidation — the body may be out of date.
    pub stale: bool,
    /// Where the answer came from, in the log's words.
    pub via: &'static str,
}

impl Fetched {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}
