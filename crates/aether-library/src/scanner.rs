use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aether_db::Db;
use aether_db::repo::{media_files, roots};
use aether_domain::{MediaFileId, RootId, ScanMode, ScanProgress, ScanTicket, TrackId};
use crossbeam_channel::bounded;
use rayon::prelude::*;

use crate::artwork::ArtworkStore;
use crate::diff::plan_diff;
use crate::ingest::{ReadyFile, apply_moves_and_removals, ingest_batch};
use crate::probe::probe_file;
use crate::walk::{WalkedFile, walk_root};

const INGEST_BATCH_SIZE: usize = 500;
const PIPELINE_CHANNEL_CAP: usize = 64;
const PROGRESS_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone)]
pub struct ScanConfig {
    pub cache_dir: PathBuf,
    pub mode: ScanMode,
    pub threads: Option<usize>,
    pub ticket: ScanTicket,
}

#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct ScanSummary {
    pub walked: u64,
    pub unchanged: u64,
    pub added: u64,
    pub updated: u64,
    pub moved: u64,
    pub removed: u64,
    pub failed: u64,
    pub cancelled: bool,
    pub elapsed_ms: u64,
}

enum ProbeTarget {
    New(WalkedFile),
    Modified(MediaFileId, TrackId, WalkedFile),
}

enum PipelineItem {
    Ready(Box<ReadyFile>),
    Failed,
}

pub struct Scanner;

impl Scanner {
    /// Scans a registered `library_roots` directory:
    /// `walk -> diff -> bounded rayon probe -> bounded channel (backpressure) -> batched ingest`.
    pub fn scan_root<F>(
        db: &Db,
        root_id: RootId,
        root_path: PathBuf,
        cfg: &ScanConfig,
        cancel: Arc<AtomicBool>,
        mut on_progress: F,
    ) -> Result<ScanSummary, String>
    where
        F: FnMut(ScanProgress),
    {
        let started = Instant::now();
        let now_ms = unix_now_ms();
        let threads = cfg.threads.unwrap_or_else(default_scan_threads).clamp(1, 4);

        let walked =
            walk_root(&root_path, threads, &cancel).map_err(|e| format!("walk failed: {e}"))?;
        if cancel.load(Ordering::Relaxed) {
            let summary = ScanSummary {
                walked: walked.len() as u64,
                cancelled: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
                ..Default::default()
            };
            on_progress(make_progress(
                cfg.ticket,
                0,
                Some(summary.walked),
                0,
                0,
                0,
                true,
            ));
            return Ok(summary);
        }

        let existing = db
            .readers()
            .read(|conn| media_files::list_for_root(conn, root_id))
            .map_err(|e| e.to_string())?;

        let total_walked = walked.len() as u64;
        let diff = plan_diff(walked, existing, cfg.mode, &cancel);
        if cancel.load(Ordering::Relaxed) {
            let summary = ScanSummary {
                walked: total_walked,
                unchanged: diff.unchanged as u64,
                cancelled: true,
                elapsed_ms: started.elapsed().as_millis() as u64,
                ..Default::default()
            };
            on_progress(make_progress(
                cfg.ticket,
                summary.unchanged,
                Some(total_walked),
                0,
                0,
                0,
                true,
            ));
            return Ok(summary);
        }

        let (moved_n, removed_n) = apply_moves_and_removals(db, diff.moved, diff.removed, now_ms)?;

        let mut targets: Vec<ProbeTarget> =
            Vec::with_capacity(diff.added.len() + diff.modified.len());
        for w in diff.added {
            targets.push(ProbeTarget::New(w));
        }
        for (mf_id, tid, w) in diff.modified {
            targets.push(ProbeTarget::Modified(mf_id, tid, w));
        }

        let mut summary = ScanSummary {
            walked: total_walked,
            unchanged: diff.unchanged as u64,
            moved: moved_n,
            removed: removed_n,
            ..Default::default()
        };

        if targets.is_empty() {
            db.writer()
                .exec(move |tx| roots::mark_scanned(tx, root_id, now_ms))
                .map_err(|e| e.to_string())?;
            summary.elapsed_ms = started.elapsed().as_millis() as u64;
            on_progress(make_progress(
                cfg.ticket,
                total_walked,
                Some(total_walked),
                0,
                0,
                0,
                true,
            ));
            return Ok(summary);
        }

        let artworks = Arc::new(ArtworkStore::open(cfg.cache_dir.clone(), db)?);
        let (tx, rx) = bounded::<PipelineItem>(PIPELINE_CHANNEL_CAP);
        let cancel_probe = Arc::clone(&cancel);
        let probed_counter = Arc::new(AtomicU64::new(diff.unchanged as u64 + moved_n));

        // Spawn bounded rayon pool on a dedicated producer thread so ingest streams concurrently
        // without holding all decoded tags/artworks in RAM.
        let db_writer_clone = db.writer().clone();
        let db_readers_clone = db.readers().clone();
        let _ = (&db_writer_clone, &db_readers_clone);

        // We only need `&Db` on the producer side when saving deduplicated artworks; instead,
        // pass extracted pictures into `ReadyFile` only if not already seen, or store artwork
        // cleanly on the consumer thread! Doing artwork persistence on the consumer thread keeps
        // DB access single-sided and avoids sharing `&Db` across `'static` threads.
        let producer = thread::Builder::new()
            .name("aether-scan-probe".to_string())
            .spawn(move || {
                let pool = rayon::ThreadPoolBuilder::new()
                    .num_threads(threads)
                    .thread_name(|i| format!("aether-scan-{i}"))
                    .build();
                let Ok(pool) = pool else {
                    return;
                };
                pool.install(|| {
                    targets.into_par_iter().for_each(|target| {
                        if cancel_probe.load(Ordering::Relaxed) {
                            return;
                        }
                        let (walked_ref, existing_media) = match &target {
                            ProbeTarget::New(w) => (w, None),
                            ProbeTarget::Modified(mf_id, tid, w) => (w, Some((*mf_id, *tid))),
                        };
                        match probe_file(walked_ref) {
                            Ok(scanned) => {
                                let item = PipelineItem::Ready(Box::new(ReadyFile {
                                    scanned,
                                    artwork_id: None,
                                    existing_media,
                                }));
                                let _ = tx.send(item);
                            }
                            Err(err) => {
                                tracing::warn!(path = %walked_ref.rel_path, error = %err, "skipping unreadable audio file");
                                let _ = tx.send(PipelineItem::Failed);
                            }
                        }
                    });
                });
            })
            .map_err(|e| format!("spawn scan probe thread: {e}"))?;

        let mut batch: Vec<ReadyFile> = Vec::with_capacity(INGEST_BATCH_SIZE);
        let mut last_emit = Instant::now();

        for item in rx {
            if cancel.load(Ordering::Relaxed) {
                summary.cancelled = true;
                break;
            }
            let scanned_now = probed_counter.fetch_add(1, Ordering::Relaxed) + 1;
            match item {
                PipelineItem::Ready(mut ready) => {
                    if let Some(pic) = ready.scanned.picture.take() {
                        match artworks.store_or_get(db, &pic) {
                            Ok(aid) => ready.artwork_id = Some(aid),
                            Err(err) => {
                                tracing::debug!(path = %ready.scanned.rel_path, error = %err, "artwork store skipped");
                            }
                        }
                    }
                    batch.push(*ready);
                    if batch.len() >= INGEST_BATCH_SIZE {
                        let chunk =
                            std::mem::replace(&mut batch, Vec::with_capacity(INGEST_BATCH_SIZE));
                        let counts = ingest_batch(db, root_id, chunk, now_ms)?;
                        summary.added += counts.added;
                        summary.updated += counts.updated;
                    }
                }
                PipelineItem::Failed => {
                    summary.failed += 1;
                }
            }

            if last_emit.elapsed() >= PROGRESS_INTERVAL {
                on_progress(make_progress(
                    cfg.ticket,
                    scanned_now,
                    Some(total_walked),
                    summary.added,
                    summary.updated,
                    summary.failed,
                    false,
                ));
                last_emit = Instant::now();
            }
        }

        // Drop `rx` implicitly (already consumed/broken) so producer unblocks immediately if cancelled.
        if !summary.cancelled && !batch.is_empty() {
            let counts = ingest_batch(db, root_id, batch, now_ms)?;
            summary.added += counts.added;
            summary.updated += counts.updated;
        }

        let _ = producer.join();

        if !summary.cancelled {
            db.writer()
                .exec(move |tx| roots::mark_scanned(tx, root_id, now_ms))
                .map_err(|e| e.to_string())?;
        }

        summary.elapsed_ms = started.elapsed().as_millis() as u64;
        on_progress(make_progress(
            cfg.ticket,
            probed_counter.load(Ordering::Relaxed),
            Some(total_walked),
            summary.added,
            summary.updated,
            summary.failed,
            true,
        ));

        Ok(summary)
    }
}

pub fn default_scan_threads() -> usize {
    let cpus = thread::available_parallelism()
        .map(|n| n.get())
        .unwrap_or(2);
    cpus.saturating_sub(1).clamp(1, 4)
}

fn unix_now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn make_progress(
    ticket: ScanTicket,
    scanned: u64,
    total: Option<u64>,
    added: u64,
    updated: u64,
    failed: u64,
    done: bool,
) -> ScanProgress {
    ScanProgress {
        ticket,
        scanned,
        total,
        added,
        updated,
        failed,
        done,
    }
}
