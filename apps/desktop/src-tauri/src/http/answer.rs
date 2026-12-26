//! What a request came to, and the form it travels to the renderer in.

use std::collections::HashMap;
use std::sync::Arc;

use serde::Serialize;

/// A finished exchange, as every caller of a single flight receives it.
#[derive(Clone)]
pub struct Fetched {
    pub status: u16,
    pub url: String,
    pub headers: HashMap<String, String>,
    pub body: Arc<Vec<u8>>,
    /// Body came from SQLite rather than the wire (304 replay, or stale-on-error).
    pub from_cache: bool,
    /// Served despite a failed/absent revalidation — the body may be out of date.
    pub stale: bool,
    /// Where the answer came from, in the log's words.
    pub via: &'static str,
}

/// Borrows from the [`Fetched`] it describes: every caller of a single flight
/// serialises the same answer, and nothing needs copying to do so.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ProxyMeta<'a> {
    status: u16,
    ok: bool,
    url: &'a str,
    headers: &'a HashMap<String, String>,
    from_cache: bool,
    stale: bool,
}

impl Fetched {
    pub fn ok(&self) -> bool {
        (200..300).contains(&self.status)
    }

    /// `[u32 LE meta length][meta JSON][body bytes]`.
    ///
    /// Tauri's IPC would turn a `Vec<u8>` field inside a JSON payload into an
    /// array of numbers, which is ruinous for tile-sized bodies. Returning a raw
    /// `ipc::Response` keeps the body as bytes, so the metadata rides in front
    /// of it in the same buffer.
    pub fn response(&self) -> tauri::ipc::Response {
        let meta = ProxyMeta {
            status: self.status,
            ok: self.ok(),
            url: &self.url,
            headers: &self.headers,
            from_cache: self.from_cache,
            stale: self.stale,
        };
        let meta = serde_json::to_vec(&meta).unwrap_or_else(|_| b"{}".to_vec());
        let mut out = Vec::with_capacity(4 + meta.len() + self.body.len());
        out.extend_from_slice(&(meta.len() as u32).to_le_bytes());
        out.extend_from_slice(&meta);
        out.extend_from_slice(&self.body);
        tauri::ipc::Response::new(out)
    }
}
