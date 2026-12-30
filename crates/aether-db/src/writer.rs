use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, bounded};
use parking_lot::Mutex;
use rusqlite::{Connection, Transaction};

use crate::error::{DbError, DbResult};

#[derive(Debug, Clone, Copy)]
pub struct WriterConfig {
    pub channel_capacity: usize,
    pub max_batch_ops: usize,
    pub max_batch_delay: Duration,
}

impl Default for WriterConfig {
    fn default() -> Self {
        Self {
            channel_capacity: 2048,
            max_batch_ops: 500,
            max_batch_delay: Duration::from_millis(100),
        }
    }
}

type SyncOp = Box<dyn FnOnce(&mut Connection) + Send + 'static>;
type BatchOp = Box<dyn FnOnce(&Transaction<'_>) -> DbResult<()> + Send + 'static>;

enum Message {
    /// Queued into the active batch transaction (flushed at `max_batch_ops` or `max_batch_delay`).
    Batched(BatchOp),
    /// Flushes any pending batch, then runs inside a transaction and replies immediately.
    Sync(SyncOp),
    /// Flushes all pending batched ops and notifies the caller.
    Flush(Sender<DbResult<()>>),
    /// Flushes pending batched ops and terminates the writer thread.
    Shutdown(Sender<DbResult<()>>),
}

#[derive(Clone)]
pub struct DbWriter {
    tx: Sender<Message>,
    handle: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl DbWriter {
    pub(crate) fn spawn(conn: Connection, cfg: WriterConfig) -> DbResult<Self> {
        let (tx, rx) = bounded(cfg.channel_capacity.max(16));
        let handle = thread::Builder::new()
            .name("aether-db-writer".to_string())
            .spawn(move || writer_loop(conn, rx, cfg))
            .map_err(|e| DbError::Io(format!("failed to spawn db writer thread: {e}")))?;

        Ok(Self {
            tx,
            handle: Arc::new(Mutex::new(Some(handle))),
        })
    }

    /// Executes `f` inside a write transaction on the dedicated writer thread and returns its result.
    pub fn exec<T, F>(&self, f: F) -> DbResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> DbResult<T> + Send + 'static,
    {
        let (reply_tx, reply_rx) = bounded(1);
        let op: SyncOp = Box::new(move |conn| {
            let outcome = match conn.transaction() {
                Ok(tx) => match f(&tx) {
                    Ok(val) => match tx.commit() {
                        Ok(()) => Ok(val),
                        Err(err) => Err(DbError::Sqlite(err)),
                    },
                    Err(err) => {
                        let _ = tx.rollback();
                        Err(err)
                    }
                },
                Err(err) => Err(DbError::Sqlite(err)),
            };
            let _ = reply_tx.send(outcome);
        });
        self.tx
            .send(Message::Sync(op))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    /// Enqueues a write operation into the writer's bounded batch queue (provides backpressure).
    pub fn enqueue_batched<F>(&self, f: F) -> DbResult<()>
    where
        F: FnOnce(&Transaction<'_>) -> DbResult<()> + Send + 'static,
    {
        self.tx
            .send(Message::Batched(Box::new(f)))
            .map_err(|_| DbError::WriterClosed)
    }

    /// Flushes all previously enqueued batched operations to disk.
    pub fn flush(&self) -> DbResult<()> {
        let (reply_tx, reply_rx) = bounded(1);
        self.tx
            .send(Message::Flush(reply_tx))
            .map_err(|_| DbError::WriterClosed)?;
        reply_rx.recv().map_err(|_| DbError::WriterClosed)?
    }

    pub fn shutdown(self) -> DbResult<()> {
        let (reply_tx, reply_rx) = bounded(1);
        let _ = self.tx.send(Message::Shutdown(reply_tx));
        let res = reply_rx.recv().unwrap_or(Ok(()));
        if let Some(handle) = self.handle.lock().take() {
            let _ = handle.join();
        }
        res
    }
}

fn writer_loop(mut conn: Connection, rx: Receiver<Message>, cfg: WriterConfig) {
    let mut pending: Vec<BatchOp> = Vec::with_capacity(cfg.max_batch_ops);
    let mut batch_started: Option<Instant> = None;

    loop {
        let msg = if let Some(started) = batch_started {
            let remaining = cfg.max_batch_delay.saturating_sub(started.elapsed());
            if remaining.is_zero() {
                if let Err(err) = flush_batch(&mut conn, &mut pending) {
                    tracing::error!(?err, "failed to flush timed db batch");
                }
                batch_started = None;
                continue;
            }
            match rx.recv_timeout(remaining) {
                Ok(m) => m,
                Err(RecvTimeoutError::Timeout) => {
                    if let Err(err) = flush_batch(&mut conn, &mut pending) {
                        tracing::error!(?err, "failed to flush timed db batch");
                    }
                    batch_started = None;
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => {
                    let _ = flush_batch(&mut conn, &mut pending);
                    break;
                }
            }
        } else {
            match rx.recv() {
                Ok(m) => m,
                Err(_) => break,
            }
        };

        match msg {
            Message::Batched(op) => {
                if batch_started.is_none() {
                    batch_started = Some(Instant::now());
                }
                pending.push(op);
                if pending.len() >= cfg.max_batch_ops {
                    if let Err(err) = flush_batch(&mut conn, &mut pending) {
                        tracing::error!(?err, "failed to flush full db batch");
                    }
                    batch_started = None;
                }
            }
            Message::Sync(op) => {
                if !pending.is_empty() {
                    if let Err(err) = flush_batch(&mut conn, &mut pending) {
                        tracing::error!(?err, "failed to flush pending batch before sync op");
                    }
                    batch_started = None;
                }
                op(&mut conn);
            }
            Message::Flush(reply) => {
                let res = flush_batch(&mut conn, &mut pending);
                batch_started = None;
                let _ = reply.send(res);
            }
            Message::Shutdown(reply) => {
                let res = flush_batch(&mut conn, &mut pending);
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
                let _ = reply.send(res);
                break;
            }
        }
    }
}

fn flush_batch(conn: &mut Connection, pending: &mut Vec<BatchOp>) -> DbResult<()> {
    if pending.is_empty() {
        return Ok(());
    }
    let tx = conn.transaction()?;
    for op in pending.drain(..) {
        op(&tx)?;
    }
    tx.commit()?;
    Ok(())
}
