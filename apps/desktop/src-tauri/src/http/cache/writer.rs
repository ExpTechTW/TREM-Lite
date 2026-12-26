//! The cache's single writer: a thread that drains the queue, applies each
//! batch in one transaction, then enforces the LRU budget.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender, SyncSender};

use rusqlite::{params, Connection, OptionalExtension, Params, Transaction};

use super::{now_ms, tune, PreparedWrite};

/// Upper bound on how many queued operations one transaction absorbs. Large
/// enough to swallow a tile burst, small enough that the writer stays
/// responsive and a crash loses little.
const MAX_BATCH: usize = 256;

pub enum WriteOp {
    Put(Box<PreparedWrite>),
    Touch(String),
    /// A 304 confirmed the stored body: its freshness starts over.
    Validated(String),
    /// Drop a row. Applied before any `Put` in the same batch, so a body
    /// queued after the drop is what remains.
    Forget(String),
    /// Round-trip probe: answered with the running byte total once the queue
    /// ahead of it has been applied and the budget enforced.
    Sync(SyncSender<i64>),
}

/// Creates the database if need be, sets WAL (a persistent property of the
/// file) and builds the schema, then starts the writer thread on it.
pub fn start(path: &Path, page_cache_kib: i64, max_bytes: i64) -> Result<Sender<WriteOp>, String> {
    let conn = Connection::open(path).map_err(|e| e.to_string())?;
    tune(&conn, page_cache_kib)?;
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         CREATE TABLE IF NOT EXISTS entries (
           key           TEXT PRIMARY KEY,
           url           TEXT NOT NULL,
           status        INTEGER NOT NULL,
           etag          TEXT,
           last_modified TEXT,
           headers       TEXT NOT NULL,
           body          BLOB NOT NULL,
           bytes         INTEGER NOT NULL,
           created_at    INTEGER NOT NULL,
           accessed_at   INTEGER NOT NULL
         );
         CREATE INDEX IF NOT EXISTS idx_entries_accessed ON entries(accessed_at);",
    )
    .map_err(|e| e.to_string())?;
    let used = conn
        .query_row("SELECT COALESCE(SUM(bytes), 0) FROM entries", [], |r| {
            r.get(0)
        })
        .map_err(|e| e.to_string())?;

    let (tx, rx) = std::sync::mpsc::channel();
    let writer = Writer {
        conn,
        used,
        max_bytes,
    };
    std::thread::Builder::new()
        .name("http-cache-writer".into())
        .spawn(move || writer.run(rx))
        .map_err(|e| e.to_string())?;
    Ok(tx)
}

struct Writer {
    conn: Connection,
    /// Running total of `bytes` over the table: what eviction goes by.
    used: i64,
    max_bytes: i64,
}

impl Writer {
    fn run(mut self, rx: Receiver<WriteOp>) {
        // Dropping the last Sender ends the loop, which happens at shutdown.
        while let Ok(first) = rx.recv() {
            let mut batch = Batch::default();
            batch.add(first);
            for op in rx.try_iter().take(MAX_BATCH - 1) {
                batch.add(op);
            }
            self.apply(&batch);
            self.evict();
            // Ack only after eviction so a waiting caller sees a settled cache.
            for ack in batch.acks {
                let _ = ack.send(self.used);
            }
        }
    }

    fn apply(&mut self, batch: &Batch) {
        let now = now_ms();
        let Ok(tx) = self.conn.transaction() else {
            return;
        };
        let mut delta = 0;
        // Before puts: a forget and a replacement queued together must leave the
        // replacement. The put then sees no previous row and accounts only itself.
        for key in &batch.forgets {
            delta += forget(&tx, key);
        }
        for p in &batch.puts {
            delta += put(&tx, p, now);
        }
        for key in &batch.touches {
            let _ = execute(
                &tx,
                "UPDATE entries SET accessed_at = ?2 WHERE key = ?1",
                params![key, now],
            );
        }
        for key in &batch.validated {
            let _ = execute(
                &tx,
                "UPDATE entries SET created_at = ?2, accessed_at = ?2 WHERE key = ?1",
                params![key, now],
            );
        }
        if tx.commit().is_ok() {
            self.used += delta;
        }
    }

    /// Drop least-recently-used rows until the table is back inside the budget.
    fn evict(&mut self) {
        while self.used > self.max_bytes {
            let Ok(victims) = coldest(&self.conn) else {
                return;
            };
            if victims.is_empty() {
                // Table is empty but the counter disagrees -- resync and stop.
                self.used = 0;
                return;
            }

            let Ok(tx) = self.conn.transaction() else {
                return;
            };
            let mut freed = 0;
            for (key, bytes) in victims {
                if self.used - freed <= self.max_bytes {
                    break;
                }
                if execute(&tx, DELETE, params![key]).is_ok() {
                    freed += bytes;
                }
            }
            if tx.commit().is_err() {
                return;
            }
            self.used -= freed;
            if freed == 0 {
                return; // no progress; stop rather than spin
            }
        }
    }
}

/// One transaction's work, sorted by kind. Repeated touches of the same key
/// are collapsed -- the 1 Hz paths hit a handful of keys over and over, and
/// one UPDATE per key per batch is enough.
#[derive(Default)]
struct Batch {
    forgets: Vec<String>,
    puts: Vec<PreparedWrite>,
    touches: Vec<String>,
    validated: Vec<String>,
    acks: Vec<SyncSender<i64>>,
}

impl Batch {
    fn add(&mut self, op: WriteOp) {
        let (keys, key) = match op {
            WriteOp::Put(p) => return self.puts.push(*p),
            WriteOp::Sync(ack) => return self.acks.push(ack),
            WriteOp::Touch(key) => (&mut self.touches, key),
            WriteOp::Validated(key) => (&mut self.validated, key),
            WriteOp::Forget(key) => (&mut self.forgets, key),
        };
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
}

const DELETE: &str = "DELETE FROM entries WHERE key = ?1";

/// Every statement is `prepare_cached`: compiled once per connection, not once
/// per queued write.
fn execute(tx: &Transaction, sql: &str, params: impl Params) -> rusqlite::Result<usize> {
    tx.prepare_cached(sql)?.execute(params)
}

/// What `key`'s row counts for in the running total; 0 without one.
fn bytes_of(tx: &Transaction, key: &str) -> i64 {
    tx.prepare_cached("SELECT bytes FROM entries WHERE key = ?1")
        .and_then(|mut stmt| stmt.query_row(params![key], |r| r.get(0)).optional())
        .ok()
        .flatten()
        .unwrap_or(0)
}

/// Deletes a row; the change to the running total.
fn forget(tx: &Transaction, key: &str) -> i64 {
    let previous = bytes_of(tx, key);
    match execute(tx, DELETE, params![key]) {
        Ok(deleted) if deleted > 0 => -previous,
        _ => 0,
    }
}

/// Inserts or replaces a row; the change to the running total.
fn put(tx: &Transaction, p: &PreparedWrite, now: i64) -> i64 {
    let previous = bytes_of(tx, &p.key);
    let written = execute(
        tx,
        "INSERT INTO entries
           (key, url, status, etag, last_modified, headers, body, bytes, created_at, accessed_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?9)
         ON CONFLICT(key) DO UPDATE SET
           url = excluded.url,
           status = excluded.status,
           etag = excluded.etag,
           last_modified = excluded.last_modified,
           headers = excluded.headers,
           body = excluded.body,
           bytes = excluded.bytes,
           created_at = excluded.created_at,
           accessed_at = excluded.accessed_at",
        params![
            p.key,
            p.url,
            p.status,
            p.etag,
            p.last_modified,
            p.headers_json,
            p.body_gz,
            p.bytes,
            now
        ],
    );
    match written {
        Ok(_) => p.bytes - previous,
        Err(_) => 0,
    }
}

/// The least recently used rows and their sizes, a batch at a time.
fn coldest(conn: &Connection) -> rusqlite::Result<Vec<(String, i64)>> {
    let mut stmt =
        conn.prepare_cached("SELECT key, bytes FROM entries ORDER BY accessed_at ASC LIMIT 256")?;
    let rows = stmt.query_map([], |r| Ok((r.get(0)?, r.get(1)?)))?;
    Ok(rows.filter_map(Result::ok).collect())
}
