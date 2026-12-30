use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};

use aether_domain::{ListHandle, TrackId};
use parking_lot::RwLock;

/// Holds snapshots of `Vec<TrackId>` for open virtualized UI track lists (`50k * 8B = 400 KB`).
pub struct ListRegistry {
    next_handle: AtomicU64,
    lists: RwLock<HashMap<ListHandle, Vec<TrackId>>>,
}

impl Default for ListRegistry {
    fn default() -> Self {
        Self::new()
    }
}

impl ListRegistry {
    pub fn new() -> Self {
        Self {
            next_handle: AtomicU64::new(1),
            lists: RwLock::new(HashMap::new()),
        }
    }

    pub fn insert(&self, ids: Vec<TrackId>) -> (ListHandle, u32) {
        let len = ids.len() as u32;
        let handle = ListHandle(self.next_handle.fetch_add(1, Ordering::Relaxed));
        self.lists.write().insert(handle, ids);
        (handle, len)
    }

    pub fn slice(&self, handle: ListHandle, start: u32, count: u16) -> Option<Vec<TrackId>> {
        let guard = self.lists.read();
        let ids = guard.get(&handle)?;
        let s = (start as usize).min(ids.len());
        let e = s.saturating_add(usize::from(count.min(256))).min(ids.len());
        Some(ids[s..e].to_vec())
    }

    pub fn all_ids(&self, handle: ListHandle) -> Option<Vec<TrackId>> {
        self.lists.read().get(&handle).cloned()
    }

    pub fn remove(&self, handle: ListHandle) {
        self.lists.write().remove(&handle);
    }

    pub fn clear(&self) {
        self.lists.write().clear();
    }
}
