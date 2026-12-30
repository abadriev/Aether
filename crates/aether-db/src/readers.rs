use std::path::Path;
use std::sync::Arc;

use crossbeam_channel::{Receiver, Sender, bounded};
use parking_lot::Mutex;
use rusqlite::{Connection, InterruptHandle};

use crate::connection;
use crate::error::{DbError, DbResult, map_rusqlite_err};

/// Pool of read-only SQLite connections supporting WAL concurrency and search interruption.
#[derive(Clone)]
pub struct DbReaders {
    inner: Arc<ReadersInner>,
}

struct ReadersInner {
    tx: Sender<Connection>,
    rx: Receiver<Connection>,
    active_search_interrupt: Mutex<Option<InterruptHandle>>,
}

struct PooledConn<'a> {
    conn: Option<Connection>,
    tx: &'a Sender<Connection>,
}

impl Drop for PooledConn<'_> {
    fn drop(&mut self) {
        if let Some(conn) = self.conn.take() {
            let _ = self.tx.send(conn);
        }
    }
}

impl DbReaders {
    pub(crate) fn open(path: &Path, count: usize) -> DbResult<Self> {
        let count = count.max(1);
        let (tx, rx) = bounded(count);
        for _ in 0..count {
            let conn = connection::open_read_only(path)?;
            tx.send(conn)
                .map_err(|_| DbError::Io("failed to seed reader pool".to_string()))?;
        }
        Ok(Self {
            inner: Arc::new(ReadersInner {
                tx,
                rx,
                active_search_interrupt: Mutex::new(None),
            }),
        })
    }

    pub fn read<T, F>(&self, f: F) -> DbResult<T>
    where
        F: FnOnce(&Connection) -> DbResult<T>,
    {
        let conn = self
            .inner
            .rx
            .recv()
            .map_err(|_| DbError::Io("reader pool closed".to_string()))?;
        let guard = PooledConn {
            conn: Some(conn),
            tx: &self.inner.tx,
        };
        let conn_ref = guard
            .conn
            .as_ref()
            .ok_or_else(|| DbError::Io("missing pooled connection".to_string()))?;
        f(conn_ref).map_err(|e| match e {
            DbError::Sqlite(se) => map_rusqlite_err(se),
            other => other,
        })
    }

    /// Cancels any previous in-flight local search query via `sqlite3_interrupt` before executing `f`.
    pub fn read_interruptible_search<T, F>(&self, f: F) -> DbResult<T>
    where
        F: FnOnce(&Connection) -> DbResult<T>,
    {
        // Interrupt previous search if one is still running.
        if let Some(prev) = self.inner.active_search_interrupt.lock().take() {
            prev.interrupt();
        }

        let conn = self
            .inner
            .rx
            .recv()
            .map_err(|_| DbError::Io("reader pool closed".to_string()))?;
        let handle = conn.get_interrupt_handle();
        *self.inner.active_search_interrupt.lock() = Some(handle);

        let guard = PooledConn {
            conn: Some(conn),
            tx: &self.inner.tx,
        };
        let conn_ref = guard
            .conn
            .as_ref()
            .ok_or_else(|| DbError::Io("missing pooled connection".to_string()))?;

        let result = f(conn_ref).map_err(|e| match e {
            DbError::Sqlite(se) => map_rusqlite_err(se),
            other => other,
        });

        *self.inner.active_search_interrupt.lock() = None;
        result
    }

    /// Explicitly interrupts the currently running local search, if any.
    pub fn interrupt_active_search(&self) {
        if let Some(handle) = self.inner.active_search_interrupt.lock().take() {
            handle.interrupt();
        }
    }
}
