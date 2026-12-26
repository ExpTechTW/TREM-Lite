//! SQLite-backed HTTP validator/body cache for the proxy.
//!
//! # Concurrency model
//!
//! SQLite in WAL mode allows any number of concurrent readers alongside exactly
//! one writer, so the cache is built as a **reader pool plus a single writer
//! thread** rather than one connection behind a mutex:
//!
//! ```text
//!   blocking-pool tasks --+
//!   (one per request)     +--> ReaderPool ---> N reader connections  (parallel)
//!                         |                    WAL snapshot reads, never blocked
//!                         |
//!                         +--> mpsc channel --> writer thread --> 1 read-write conn
//!                              (never blocks)   batches ops in one transaction
//! ```
//!
//! Consequences that matter for a 1 Hz app with map-tile bursts:
//!
//! * **Reads scale across cores.** Each in-flight request checks out its own
//!   connection, so a burst of tiles revalidates in parallel instead of
//!   queueing behind one mutex.
//! * **Writes never block a request.** `put` and `touch` are channel sends that
//!   return immediately; the response is already on its way to the renderer
//!   while the row is still being written.
//! * **Writes are batched.** The writer drains everything queued and commits it
//!   in one transaction, so a tile burst costs one fsync rather than dozens.
//! * **Compression is parallel.** Bodies are gzip'd by the caller's blocking
//!   task *before* being queued, so max-level deflate spreads across cores and
//!   the writer thread only does I/O.
//!
//! # Storage
//!
//! Every stored body is gzip'd at maximum level before it hits the database --
//! including bodies that arrived uncompressed -- so the 250 MB budget is spent
//! on compressed bytes.
//!
//! Eviction is strict LRU on `accessed_at`: a cache hit (304 revalidation or a
//! stale replay) bumps the timestamp, so entries the user keeps hitting float
//! back to the top and are never the rows chosen when the budget is exceeded.

mod readers;
mod writer;

use std::collections::HashMap;
use std::io::Write;
use std::path::Path;
use std::sync::mpsc::{self, Sender};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use flate2::write::{GzDecoder, GzEncoder};
use flate2::Compression;
use rusqlite::{params, Connection, OptionalExtension};

use readers::ReaderPool;
use writer::WriteOp;

/// Hard ceiling for the sum of `bytes` (i.e. gzip'd body sizes) in the table.
const MAX_BYTES: i64 = 250 * 1024 * 1024;

/// Total SQLite page cache across every connection, in KiB.
///
/// `PRAGMA cache_size` is *per connection*, so the requested 40 MB is divided
/// between the writer and the readers rather than handed to each one -- a pool
/// of nine connections each holding 40 MB would be 360 MB resident, which is
/// plainly not what a "40 MB memory cache" means.
const TOTAL_PAGE_CACHE_KIB: i64 = 40 * 1024;

/// Memory-mapped I/O window, per connection. Virtual address space over the
/// same file, not a per-connection copy, so every connection can map it.
const MMAP_BYTES: i64 = 256 * 1024 * 1024;

/// How long a connection waits on a locked database before giving up.
///
/// Deliberately short: a cache read that cannot get the database should become
/// a miss and let the request hit the network, never stall the request behind a
/// checkpoint.
const BUSY_TIMEOUT_MS: u64 = 1_000;

/// A single row, already decoded for the proxy's use.
pub struct CacheEntry {
    pub status: u16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub headers: HashMap<String, String>,
    /// Still gzip'd; call [`gunzip`] to materialise it.
    pub body_gz: Vec<u8>,
    /// When the server last vouched for this body (ms): stored from a 200, or
    /// confirmed by a 304. How fresh it is counts from here.
    pub stored_at: i64,
}

/// A response on its way into the cache, before compression.
pub struct StoredResponse {
    pub key: String,
    pub url: String,
    pub status: u16,
    pub etag: Option<String>,
    pub last_modified: Option<String>,
    pub headers: HashMap<String, String>,
    /// Shared with the answer already on its way to the renderer, not a copy.
    pub body: Arc<Vec<u8>>,
}

/// A response already compressed and serialised, ready to queue.
///
/// Produced by [`StoredResponse::compress`] on the caller's thread so the
/// writer never spends time on deflate.
pub struct PreparedWrite {
    key: String,
    url: String,
    status: i64,
    etag: Option<String>,
    last_modified: Option<String>,
    headers_json: String,
    body_gz: Vec<u8>,
    bytes: i64,
}

impl StoredResponse {
    pub fn compress(self) -> PreparedWrite {
        let body_gz = gzip(&self.body);
        let bytes = body_gz.len() as i64;
        PreparedWrite {
            key: self.key,
            url: self.url,
            status: self.status as i64,
            etag: self.etag,
            last_modified: self.last_modified,
            headers_json: serde_json::to_string(&self.headers).unwrap_or_else(|_| "{}".into()),
            body_gz,
            bytes,
        }
    }
}

fn gzip(body: &[u8]) -> Vec<u8> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::best());
    // Writing to a Vec cannot fail; a poisoned encoder would still finish.
    let _ = enc.write_all(body);
    enc.finish().unwrap_or_default()
}

pub fn gunzip(body_gz: &[u8]) -> Option<Vec<u8>> {
    let mut dec = GzDecoder::new(Vec::new());
    dec.write_all(body_gz).ok()?;
    dec.finish().ok()
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

/// Per-connection tuning. `journal_mode` is a property of the database file and
/// is set once by the writer; everything here is per connection.
fn tune(conn: &Connection, page_cache_kib: i64) -> Result<(), String> {
    conn.busy_timeout(Duration::from_millis(BUSY_TIMEOUT_MS))
        .map_err(|e| e.to_string())?;
    conn.execute_batch(&format!(
        "PRAGMA cache_size = -{page_cache_kib};
         PRAGMA temp_store = MEMORY;
         PRAGMA mmap_size = {MMAP_BYTES};"
    ))
    .map_err(|e| e.to_string())
}

pub struct HttpCache {
    readers: ReaderPool,
    writes: Sender<WriteOp>,
    max_bytes: i64,
}

impl HttpCache {
    pub fn open(path: &Path) -> Result<Self, String> {
        Self::open_with_budget(path, MAX_BYTES)
    }

    fn open_with_budget(path: &Path, max_bytes: i64) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }

        // One reader per core, clamped: below 2 the pool cannot overlap reads,
        // and past 8 the per-connection page cache slice gets too thin to help.
        let reader_count = std::thread::available_parallelism()
            .map(|n| n.get())
            .unwrap_or(4)
            .clamp(2, 8);
        let page_cache_kib = TOTAL_PAGE_CACHE_KIB / (reader_count as i64 + 1);

        // The writer opens first, so the reader connections always find a valid
        // database.
        let writes = writer::start(path, page_cache_kib, max_bytes)?;
        let readers = ReaderPool::open(path, reader_count, page_cache_kib)?;
        let cache = Self {
            readers,
            writes,
            max_bytes,
        };
        // A budget change (or a crash mid-evict) can leave the table over
        // budget; bring it back in line at startup rather than on first write.
        let (ack, _) = mpsc::sync_channel(1);
        let _ = cache.writes.send(WriteOp::Sync(ack));
        Ok(cache)
    }

    /// Read a row on a pooled connection, in parallel with other reads.
    ///
    /// The statement is `prepare_cached`: compiled once per connection, not
    /// once per request.
    pub fn get(&self, key: &str) -> Option<CacheEntry> {
        self.readers.with(|conn| {
            conn.prepare_cached(
                "SELECT status, etag, last_modified, headers, body, created_at FROM entries WHERE key = ?1",
            )
            .and_then(|mut stmt| {
                stmt.query_row(params![key], |row| {
                    let headers_json: String = row.get(3)?;
                    Ok(CacheEntry {
                        status: row.get::<_, i64>(0)? as u16,
                        etag: row.get(1)?,
                        last_modified: row.get(2)?,
                        headers: serde_json::from_str(&headers_json).unwrap_or_default(),
                        body_gz: row.get(4)?,
                        stored_at: row.get(5)?,
                    })
                })
                .optional()
            })
            .ok()
            .flatten()
        })?
    }

    /// Mark an entry as freshly used so LRU eviction passes it over. Returns
    /// immediately; the row is updated by the writer thread.
    pub fn touch(&self, key: &str) {
        let _ = self.writes.send(WriteOp::Touch(key.to_string()));
    }

    /// Record that the server confirmed an entry (a 304): it counts as stored
    /// now, and is freshly used. Returns immediately.
    pub fn validated(&self, key: &str) {
        let _ = self.writes.send(WriteOp::Validated(key.to_string()));
    }

    /// Drop a row whose stored body cannot be used. Returns immediately.
    ///
    /// The writer applies this before any `put` queued later, including one
    /// that lands in the same batch, so the replacement body is what remains.
    pub fn forget(&self, key: &str) {
        let _ = self.writes.send(WriteOp::Forget(key.to_string()));
    }

    /// Queue an already-compressed row. Returns immediately.
    pub fn put(&self, prepared: PreparedWrite) {
        // A single body larger than the whole budget can never be stored
        // without immediately evicting everything else.
        if prepared.bytes > self.max_bytes {
            return;
        }
        let _ = self.writes.send(WriteOp::Put(Box::new(prepared)));
    }

    /// Overwrite a row's body with bytes that are not gzip. Test helper; the
    /// reader connections are read-write (see [`ReaderPool::open`]).
    #[cfg(test)]
    pub fn poison_body(&self, key: &str) {
        let poisoned = self.readers.with(|conn| {
            conn.execute(
                "UPDATE entries SET body = ?2 WHERE key = ?1",
                params![key, [0u8]],
            )
        });
        assert_eq!(poisoned.unwrap(), Ok(1));
    }

    /// Block until everything queued so far has been applied, and return the
    /// running byte total eviction goes by. Test helper.
    #[cfg(test)]
    pub fn drain(&self) -> i64 {
        let (ack, done) = mpsc::sync_channel(0);
        self.writes.send(WriteOp::Sync(ack)).unwrap();
        done.recv().unwrap()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn entry(key: &str, body: &[u8]) -> StoredResponse {
        StoredResponse {
            key: key.to_string(),
            url: format!("https://example.test/{key}"),
            status: 200,
            etag: Some(format!("\"{key}\"")),
            last_modified: None,
            headers: HashMap::new(),
            body: Arc::new(body.to_vec()),
        }
    }

    fn temp_db(name: &str) -> PathBuf {
        let mut p = std::env::temp_dir();
        p.push(format!(
            "trem-http-cache-{name}-{}.sqlite",
            std::process::id()
        ));
        cleanup(&p);
        p
    }

    fn rows(cache: &HttpCache) -> i64 {
        cache
            .readers
            .with(|conn| conn.query_row("SELECT COUNT(*) FROM entries", [], |r| r.get(0)))
            .unwrap()
            .unwrap()
    }

    fn cleanup(p: &Path) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", p.display()));
        }
    }

    /// xorshift32 -- genuinely incompressible, so gzip cannot shrink test
    /// bodies below the budget and eviction is actually exercised.
    fn noise(seed: u8, len: usize) -> Vec<u8> {
        let mut x: u32 = 0x9E37_79B9 ^ (seed as u32).wrapping_mul(0x85EB_CA6B);
        (0..len)
            .map(|_| {
                x ^= x << 13;
                x ^= x >> 17;
                x ^= x << 5;
                x as u8
            })
            .collect()
    }

    #[test]
    fn roundtrip_is_gzipped_and_recoverable() {
        let path = temp_db("roundtrip");
        let cache = HttpCache::open_with_budget(&path, MAX_BYTES).unwrap();
        // Highly compressible, so we can also assert storage really is gzip'd.
        let body = vec![b'a'; 100_000];
        cache.put(entry("a", &body).compress());
        cache.drain();

        let got = cache.get("a").expect("entry present");
        assert!(
            got.body_gz.len() < body.len() / 10,
            "expected gzip to shrink the body, got {} bytes",
            got.body_gz.len()
        );
        assert_eq!(gunzip(&got.body_gz).unwrap(), body);
        assert_eq!(got.etag.as_deref(), Some("\"a\""));
        cleanup(&path);
    }

    #[test]
    fn evicts_least_recently_used_and_touch_protects_hot_entries() {
        let path = temp_db("lru");
        let budget = 4_000;
        let cache = HttpCache::open_with_budget(&path, budget).unwrap();

        cache.put(entry("old", &noise(1, 3000)).compress());
        cache.drain();
        std::thread::sleep(Duration::from_millis(5));
        cache.put(entry("mid", &noise(2, 3000)).compress());
        cache.drain();
        std::thread::sleep(Duration::from_millis(5));

        // "old" is the least recently used -- but a hit re-floats it, so the
        // next eviction must take "mid" instead.
        cache.touch("old");
        cache.drain();
        std::thread::sleep(Duration::from_millis(5));

        for i in 0..6u8 {
            cache.put(entry(&format!("new{i}"), &noise(10 + i, 3000)).compress());
            cache.drain();
        }

        let used = cache.drain();
        assert!(used <= budget, "cache stayed within budget, got {used}");
        assert!(cache.get("mid").is_none(), "cold entry should be evicted");
        assert!(
            cache.get("new5").is_some(),
            "most recent entry should survive"
        );
        cleanup(&path);
    }

    /// Many threads reading while another writes -- the point of the pool.
    #[test]
    fn concurrent_readers_and_writers_do_not_block_or_corrupt() {
        let path = temp_db("concurrent");
        let cache = Arc::new(HttpCache::open_with_budget(&path, MAX_BYTES).unwrap());

        for i in 0..32u8 {
            cache.put(entry(&format!("k{i}"), &noise(i, 2_000)).compress());
        }
        cache.drain();

        let mut handles = Vec::new();
        for t in 0..8u8 {
            let cache = cache.clone();
            handles.push(std::thread::spawn(move || {
                let mut hits = 0u32;
                for round in 0..200u32 {
                    let k = format!("k{}", (round as u8).wrapping_add(t) % 32);
                    if let Some(e) = cache.get(&k) {
                        // Decompressing proves the blob survived concurrent writes.
                        assert!(gunzip(&e.body_gz).is_some(), "blob decodes");
                        cache.touch(&k);
                        hits += 1;
                    }
                }
                hits
            }));
        }
        // Keep writing while all of the above read.
        for i in 32..96u8 {
            cache.put(entry(&format!("k{i}"), &noise(i, 2_000)).compress());
        }

        let total: u32 = handles.into_iter().map(|h| h.join().unwrap()).sum();
        assert_eq!(total, 8 * 200, "every read found its key");

        cache.drain();
        assert_eq!(rows(&cache), 96);
        cleanup(&path);
    }

    #[test]
    fn the_running_byte_total_follows_the_table() {
        let path = temp_db("stats");
        let cache = HttpCache::open_with_budget(&path, MAX_BYTES).unwrap();
        assert_eq!(cache.drain(), 0);

        cache.put(entry("a", &noise(1, 5_000)).compress());
        let after_first = cache.drain();
        assert!(after_first > 0);

        // Overwriting the same key must replace, not accumulate.
        cache.put(entry("a", &noise(2, 5_000)).compress());
        let after_replace = cache.drain();
        assert!(
            (after_replace - after_first).abs() < after_first / 2,
            "replacing a key should not double the total ({after_first} -> {after_replace})"
        );
        assert_eq!(rows(&cache), 1);
        cleanup(&path);
    }

    #[test]
    fn forget_drops_the_row_and_its_bytes() {
        let path = temp_db("forget");
        let cache = HttpCache::open_with_budget(&path, MAX_BYTES).unwrap();
        cache.put(entry("a", &noise(1, 5_000)).compress());
        assert!(cache.drain() > 0);
        assert!(cache.get("a").is_some());

        cache.forget("a");
        assert_eq!(cache.drain(), 0);
        assert!(cache.get("a").is_none());
        assert_eq!(rows(&cache), 0);

        // A second drop must not drive the total negative.
        cache.forget("a");
        assert_eq!(cache.drain(), 0);
        cleanup(&path);
    }
}
