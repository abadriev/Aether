use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};

use aether_db::repo::media_files::StoredRootFile;
use aether_domain::{MediaFileId, ScanMode, TrackId};

use crate::walk::WalkedFile;

const PARTIAL_HASH_CHUNK: usize = 64 * 1024;

#[derive(Debug, Default)]
pub struct DiffPlan {
    pub unchanged: usize,
    pub added: Vec<WalkedFile>,
    pub modified: Vec<(MediaFileId, TrackId, WalkedFile)>,
    pub moved: Vec<(MediaFileId, WalkedFile)>,
    pub removed: Vec<(MediaFileId, TrackId)>,
}

/// Computes a fast partial BLAKE3 fingerprint over the first 64 KB, last 64 KB, and exact file size.
pub fn compute_partial_hash(path: &Path, size_bytes: u64) -> std::io::Result<Vec<u8>> {
    let mut file = File::open(path)?;
    let mut hasher = blake3::Hasher::new();
    hasher.update(&size_bytes.to_le_bytes());

    let mut buf = vec![0u8; PARTIAL_HASH_CHUNK];
    let head_read = read_up_to(&mut file, &mut buf)?;
    hasher.update(&buf[..head_read]);

    if size_bytes > PARTIAL_HASH_CHUNK as u64 {
        let tail_start = size_bytes.saturating_sub(PARTIAL_HASH_CHUNK as u64);
        file.seek(SeekFrom::Start(tail_start))?;
        let tail_read = read_up_to(&mut file, &mut buf)?;
        hasher.update(&buf[..tail_read]);
    }

    Ok(hasher.finalize().as_bytes().to_vec())
}

fn read_up_to(file: &mut File, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut total = 0;
    while total < buf.len() {
        let n = file.read(&mut buf[total..])?;
        if n == 0 {
            break;
        }
        total += n;
    }
    Ok(total)
}

/// Compares walked files on disk against existing DB records for the root:
/// - Unchanged `(path, size, mtime_ns)` are skipped in Incremental mode without opening files.
/// - Deleted + Added files with identical `partial_hash` are classified as `moved` (no re-probe).
pub fn plan_diff(
    walked: Vec<WalkedFile>,
    existing: Vec<StoredRootFile>,
    mode: ScanMode,
    cancel: &AtomicBool,
) -> DiffPlan {
    let mut by_path: HashMap<String, StoredRootFile> = HashMap::with_capacity(existing.len());
    for item in existing {
        by_path.insert(item.path.clone(), item);
    }

    let mut plan = DiffPlan::default();
    let mut newly_seen = Vec::new();

    for file in walked {
        if cancel.load(Ordering::Relaxed) {
            return plan;
        }
        if let Some(stored) = by_path.remove(&file.rel_path) {
            if mode == ScanMode::Incremental
                && stored.size_bytes == file.size_bytes
                && stored.mtime_ns == file.mtime_ns
            {
                plan.unchanged += 1;
            } else {
                plan.modified.push((stored.id, stored.track_id, file));
            }
        } else {
            newly_seen.push(file);
        }
    }

    // Remaining entries in `by_path` were not seen at their old paths -> candidate removals or moves.
    let mut removed_by_hash: HashMap<Vec<u8>, Vec<StoredRootFile>> = HashMap::new();
    let mut unhashed_removed = Vec::new();

    for (_, stored) in by_path {
        if let Some(h) = stored.partial_hash.clone() {
            removed_by_hash.entry(h).or_default().push(stored);
        } else {
            unhashed_removed.push(stored);
        }
    }

    for file in newly_seen {
        if cancel.load(Ordering::Relaxed) {
            return plan;
        }
        if !removed_by_hash.is_empty()
            && let Ok(ph) = compute_partial_hash(&file.abs_path, file.size_bytes)
            && let Some(bucket) = removed_by_hash.get_mut(&ph)
            && let Some(matched) = bucket.pop()
        {
            if bucket.is_empty() {
                removed_by_hash.remove(&ph);
            }
            plan.moved.push((matched.id, file));
            continue;
        }
        plan.added.push(file);
    }

    for stored in unhashed_removed {
        plan.removed.push((stored.id, stored.track_id));
    }
    for (_, bucket) in removed_by_hash {
        for stored in bucket {
            plan.removed.push((stored.id, stored.track_id));
        }
    }

    plan
}
