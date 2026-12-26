//! The cache's reader connections.

use std::path::Path;
use std::sync::{Condvar, Mutex};

use rusqlite::{Connection, OpenFlags};

use super::tune;

/// Fixed-size pool of reader connections: they only ever SELECT, though they
/// are opened read-write (see `open`).
///
/// Reads run on tokio's bounded blocking pool, so a checkout blocks only when
/// every connection is already busy, and then only until one is returned.
pub struct ReaderPool {
    idle: Mutex<Vec<Connection>>,
    available: Condvar,
}

impl ReaderPool {
    pub fn open(path: &Path, size: usize, page_cache_kib: i64) -> Result<Self, String> {
        let mut conns = Vec::with_capacity(size);
        for _ in 0..size {
            // Opened read-WRITE even though these connections only ever SELECT.
            //
            // A SQLITE_OPEN_READ_ONLY connection cannot run WAL-index recovery
            // or help with a checkpoint, so while the writer checkpoints it can
            // only sit on SQLITE_BUSY until the busy timeout expires. That cost
            // roughly 145 s of stalled tile reads in testing. A read-write
            // handle participates normally and the stall disappears; NO_MUTEX
            // is safe because the pool hands each connection to one thread at a
            // time.
            let conn = Connection::open_with_flags(
                path,
                OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            )
            .map_err(|e| e.to_string())?;
            tune(&conn, page_cache_kib)?;
            conns.push(conn);
        }
        Ok(Self {
            idle: Mutex::new(conns),
            available: Condvar::new(),
        })
    }

    /// Run `f` against a pooled connection, returning it afterwards even if
    /// `f` unwinds.
    pub fn with<T>(&self, f: impl FnOnce(&Connection) -> T) -> Option<T> {
        let conn = {
            let mut idle = self.idle.lock().ok()?;
            while idle.is_empty() {
                idle = self.available.wait(idle).ok()?;
            }
            idle.pop()?
        };

        struct Return<'a>(&'a ReaderPool, Option<Connection>);
        impl Drop for Return<'_> {
            fn drop(&mut self) {
                if let (Ok(mut idle), Some(conn)) = (self.0.idle.lock(), self.1.take()) {
                    idle.push(conn);
                    self.0.available.notify_one();
                }
            }
        }

        let guard = Return(self, Some(conn));
        let conn = guard.1.as_ref()?;
        Some(f(conn))
    }
}
