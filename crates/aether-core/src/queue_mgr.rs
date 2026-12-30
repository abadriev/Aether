use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use aether_db::Db;
use aether_db::repo::queue as db_queue;
use aether_domain::{
    CoreError, EnqueuePos, QueueItemId, QueueOrigin, QueueWindow, RepeatMode, TrackId,
    fractional_index,
};
use parking_lot::RwLock;

struct QueueInner {
    entries: Vec<(QueueItemId, TrackId)>,
    current_item: Option<QueueItemId>,
    shuffle: bool,
    repeat: RepeatMode,
}

/// Manages playback queue ordering, shuffle keys, repeat mode, and persistence in SQLite.
pub struct QueueManager {
    db: Arc<Db>,
    version: AtomicU64,
    inner: RwLock<QueueInner>,
}

impl QueueManager {
    pub fn restore(
        db: Arc<Db>,
        initial_version: u64,
        current_item: Option<QueueItemId>,
        shuffle: bool,
        repeat: RepeatMode,
    ) -> Result<Self, CoreError> {
        let entries = db
            .readers()
            .read(|conn| db_queue::list_entries(conn, shuffle))
            .map_err(|e| CoreError::Db(e.to_string()))?;

        let valid_current = current_item.filter(|cid| entries.iter().any(|(id, _)| id == cid));
        Ok(Self {
            db,
            version: AtomicU64::new(initial_version),
            inner: RwLock::new(QueueInner {
                entries,
                current_item: valid_current,
                shuffle,
                repeat,
            }),
        })
    }

    pub fn version(&self) -> u64 {
        self.version.load(Ordering::Acquire)
    }

    fn bump_version(&self) -> u64 {
        self.version.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub fn shuffle(&self) -> bool {
        self.inner.read().shuffle
    }

    pub fn repeat(&self) -> RepeatMode {
        self.inner.read().repeat
    }

    pub fn current_item(&self) -> Option<QueueItemId> {
        self.inner.read().current_item
    }

    pub fn current_entry(&self) -> Option<(QueueItemId, TrackId)> {
        let g = self.inner.read();
        let cid = g.current_item?;
        g.entries.iter().copied().find(|(id, _)| *id == cid)
    }

    pub fn current_index(&self) -> Option<u32> {
        let g = self.inner.read();
        let cid = g.current_item?;
        g.entries
            .iter()
            .position(|(id, _)| *id == cid)
            .map(|i| i as u32)
    }

    pub fn track_for_item(&self, item: QueueItemId) -> Option<TrackId> {
        self.inner
            .read()
            .entries
            .iter()
            .find(|(id, _)| *id == item)
            .map(|(_, tid)| *tid)
    }

    pub fn set_current_item(&self, item: Option<QueueItemId>) {
        self.inner.write().current_item = item;
    }

    /// Replaces the entire queue and selects `start_index`. Returns `(selected_item, selected_track, new_version)`.
    pub fn replace_and_select(
        &self,
        track_ids: Vec<TrackId>,
        start_index: u32,
        origin: QueueOrigin,
    ) -> Result<(Option<(QueueItemId, TrackId)>, u64), CoreError> {
        let shuffle = self.inner.read().shuffle;
        let ids_copy = track_ids.clone();
        let inserted = self
            .db
            .writer()
            .exec(move |tx| db_queue::replace_all(tx, &ids_copy, origin))
            .map_err(|e| CoreError::Db(e.to_string()))?;

        let mut pairs: Vec<(QueueItemId, TrackId)> = inserted.into_iter().zip(track_ids).collect();
        let chosen_idx = (start_index as usize).min(pairs.len().saturating_sub(1));
        let chosen = pairs.get(chosen_idx).copied();

        if shuffle && !pairs.is_empty() {
            let pinned = chosen.map(|c| c.0);
            let shuffled = build_shuffled_order(&pairs, pinned);
            let keys = assign_fractional_keys(&shuffled);
            let db_keys = keys.clone();
            self.db
                .writer()
                .exec(move |tx| db_queue::set_shuffle_keys(tx, &db_keys))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            pairs = shuffled;
        }

        let ver = self.bump_version();
        let mut g = self.inner.write();
        g.entries = pairs;
        g.current_item = chosen.map(|c| c.0);
        Ok((chosen, ver))
    }

    pub fn enqueue(
        &self,
        track_ids: Vec<TrackId>,
        at: EnqueuePos,
        origin: QueueOrigin,
    ) -> Result<u64, CoreError> {
        if track_ids.is_empty() {
            return Ok(self.version());
        }
        let (cur_item, shuffle) = {
            let g = self.inner.read();
            (g.current_item, g.shuffle)
        };
        let ids_copy = track_ids.clone();
        let inserted = self
            .db
            .writer()
            .exec(move |tx| match at {
                EnqueuePos::Next => db_queue::insert_after(tx, cur_item, &ids_copy, true, origin),
                EnqueuePos::End => db_queue::append(tx, &ids_copy, false, origin),
            })
            .map_err(|e| CoreError::Db(e.to_string()))?;

        if shuffle {
            // Re-assign shuffle keys so newly enqueued Next items appear right after current_item.
            let mut g = self.inner.write();
            let new_pairs: Vec<(QueueItemId, TrackId)> =
                inserted.into_iter().zip(track_ids).collect();
            match at {
                EnqueuePos::Next => {
                    let pos = g
                        .current_item
                        .and_then(|cid| g.entries.iter().position(|(id, _)| *id == cid))
                        .map(|i| i + 1)
                        .unwrap_or(0);
                    g.entries.splice(pos..pos, new_pairs);
                }
                EnqueuePos::End => {
                    g.entries.extend(new_pairs);
                }
            }
            let keys = assign_fractional_keys(&g.entries);
            drop(g);
            self.db
                .writer()
                .exec(move |tx| db_queue::set_shuffle_keys(tx, &keys))
                .map_err(|e| CoreError::Db(e.to_string()))?;
        } else {
            let entries = self
                .db
                .readers()
                .read(|conn| db_queue::list_entries(conn, false))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            self.inner.write().entries = entries;
        }

        Ok(self.bump_version())
    }

    pub fn move_item(
        &self,
        item: QueueItemId,
        before: Option<QueueItemId>,
    ) -> Result<u64, CoreError> {
        let shuffle = self.inner.read().shuffle;
        if shuffle {
            let mut g = self.inner.write();
            let Some(from_idx) = g.entries.iter().position(|(id, _)| *id == item) else {
                return Err(CoreError::NotFound);
            };
            let entry = g.entries.remove(from_idx);
            let to_idx = match before {
                Some(bid) => g
                    .entries
                    .iter()
                    .position(|(id, _)| *id == bid)
                    .unwrap_or(g.entries.len()),
                None => g.entries.len(),
            };
            g.entries.insert(to_idx, entry);
            let keys = assign_fractional_keys(&g.entries);
            drop(g);
            self.db
                .writer()
                .exec(move |tx| db_queue::set_shuffle_keys(tx, &keys))
                .map_err(|e| CoreError::Db(e.to_string()))?;
        } else {
            self.db
                .writer()
                .exec(move |tx| db_queue::move_item(tx, item, before))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            let entries = self
                .db
                .readers()
                .read(|conn| db_queue::list_entries(conn, false))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            self.inner.write().entries = entries;
        }
        Ok(self.bump_version())
    }

    pub fn remove(&self, items: Vec<QueueItemId>) -> Result<u64, CoreError> {
        if items.is_empty() {
            return Ok(self.version());
        }
        let items_copy = items.clone();
        self.db
            .writer()
            .exec(move |tx| db_queue::remove(tx, &items_copy))
            .map_err(|e| CoreError::Db(e.to_string()))?;

        let mut g = self.inner.write();
        g.entries.retain(|(id, _)| !items.contains(id));
        if let Some(cid) = g.current_item
            && items.contains(&cid)
        {
            g.current_item = g.entries.first().map(|(id, _)| *id);
        }
        Ok(self.bump_version())
    }

    pub fn clear(&self) -> Result<u64, CoreError> {
        self.db
            .writer()
            .exec(|tx| db_queue::clear(tx))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let mut g = self.inner.write();
        g.entries.clear();
        g.current_item = None;
        Ok(self.bump_version())
    }

    pub fn set_shuffle(&self, on: bool) -> Result<u64, CoreError> {
        let (was_on, current_item) = {
            let g = self.inner.read();
            (g.shuffle, g.current_item)
        };
        if was_on == on {
            return Ok(self.version());
        }

        if on {
            let base = self
                .db
                .readers()
                .read(|conn| db_queue::list_entries(conn, false))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            let shuffled = build_shuffled_order(&base, current_item);
            let keys = assign_fractional_keys(&shuffled);
            self.db
                .writer()
                .exec(move |tx| db_queue::set_shuffle_keys(tx, &keys))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            let mut g = self.inner.write();
            g.shuffle = true;
            g.entries = shuffled;
        } else {
            let base = self
                .db
                .readers()
                .read(|conn| db_queue::list_entries(conn, false))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            let clear_keys: Vec<(QueueItemId, Option<String>)> =
                base.iter().map(|(id, _)| (*id, None)).collect();
            self.db
                .writer()
                .exec(move |tx| db_queue::set_shuffle_keys(tx, &clear_keys))
                .map_err(|e| CoreError::Db(e.to_string()))?;
            let mut g = self.inner.write();
            g.shuffle = false;
            g.entries = base;
        }
        Ok(self.bump_version())
    }

    pub fn set_repeat(&self, mode: RepeatMode) {
        self.inner.write().repeat = mode;
    }

    /// Computes the next item to play after `from_item` (or `current_item`), respecting `RepeatMode`.
    pub fn peek_next(&self, manual_skip: bool) -> Option<(QueueItemId, TrackId)> {
        let g = self.inner.read();
        if g.entries.is_empty() {
            return None;
        }
        let cur_idx = g
            .current_item
            .and_then(|cid| g.entries.iter().position(|(id, _)| *id == cid));

        match cur_idx {
            None => g.entries.first().copied(),
            Some(idx) => {
                if !manual_skip && g.repeat == RepeatMode::One {
                    return Some(g.entries[idx]);
                }
                if idx + 1 < g.entries.len() {
                    Some(g.entries[idx + 1])
                } else if g.repeat == RepeatMode::All
                    || (!manual_skip && g.repeat == RepeatMode::One)
                {
                    g.entries.first().copied()
                } else {
                    None
                }
            }
        }
    }

    /// Computes the previous item to play, wrapping around if `RepeatMode::All`.
    pub fn peek_previous(&self) -> Option<(QueueItemId, TrackId)> {
        let g = self.inner.read();
        if g.entries.is_empty() {
            return None;
        }
        let cur_idx = g
            .current_item
            .and_then(|cid| g.entries.iter().position(|(id, _)| *id == cid));
        match cur_idx {
            None => g.entries.first().copied(),
            Some(0) => {
                if g.repeat == RepeatMode::All {
                    g.entries.last().copied()
                } else {
                    Some(g.entries[0])
                }
            }
            Some(idx) => Some(g.entries[idx - 1]),
        }
    }

    pub fn window(&self, start: u32, count: u16) -> Result<QueueWindow, CoreError> {
        let (shuffle, current_index, total_len) = {
            let g = self.inner.read();
            let idx = g
                .current_item
                .and_then(|cid| g.entries.iter().position(|(id, _)| *id == cid))
                .map(|i| i as u32);
            (g.shuffle, idx, g.entries.len() as u32)
        };
        let version = self.version();
        let items = self
            .db
            .readers()
            .read(|conn| db_queue::window(conn, shuffle, start, count))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        Ok(QueueWindow {
            version,
            total_len,
            current_index,
            start,
            items,
        })
    }
}

fn build_shuffled_order(
    entries: &[(QueueItemId, TrackId)],
    pinned_first: Option<QueueItemId>,
) -> Vec<(QueueItemId, TrackId)> {
    let mut pinned = None;
    let mut rest = Vec::with_capacity(entries.len());
    for &e in entries {
        if pinned_first == Some(e.0) {
            pinned = Some(e);
        } else {
            rest.push(e);
        }
    }

    // Fast, deterministic-quality xorshift64* Fisher-Yates seeded from wall-clock nanos.
    let mut state = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9E37_79B9_7F4A_7C15)
        | 1;
    for i in (1..rest.len()).rev() {
        state ^= state >> 12;
        state ^= state << 25;
        state ^= state >> 27;
        let rnd = state.wrapping_mul(0x2545_F491_4F6C_DD1D);
        let j = (rnd as usize) % (i + 1);
        rest.swap(i, j);
    }

    let mut out = Vec::with_capacity(entries.len());
    if let Some(p) = pinned {
        out.push(p);
    }
    out.extend(rest);
    out
}

fn assign_fractional_keys(
    entries: &[(QueueItemId, TrackId)],
) -> Vec<(QueueItemId, Option<String>)> {
    let mut prev: Option<String> = None;
    let mut out = Vec::with_capacity(entries.len());
    for &(id, _) in entries {
        let key = fractional_index::between(prev.as_deref(), None);
        out.push((id, Some(key.clone())));
        prev = Some(key);
    }
    out
}
