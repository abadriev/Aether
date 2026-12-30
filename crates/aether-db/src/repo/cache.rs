use aether_domain::{ArtworkId, CacheEntryId, CacheEntryKind, CacheUsage, MediaFileId};
use rusqlite::{Connection, params};

use crate::error::DbResult;

#[derive(Debug, Clone)]
pub struct NewCacheEntry {
    pub kind: CacheEntryKind,
    pub media_file_id: Option<MediaFileId>,
    pub artwork_id: Option<ArtworkId>,
    pub path: String,
    pub size_bytes: u64,
    pub pinned: bool,
    pub now_ms: i64,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EvictionCandidate {
    pub id: CacheEntryId,
    pub path: String,
    pub size_bytes: u64,
}

pub fn insert(conn: &Connection, e: &NewCacheEntry) -> DbResult<CacheEntryId> {
    conn.execute(
        "INSERT INTO cache_entries (
            kind, media_file_id, artwork_id, path, size_bytes, pinned, last_access_at, created_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7)",
        params![
            e.kind.as_i64(),
            e.media_file_id.map(|id| id.0),
            e.artwork_id.map(|id| id.0),
            e.path,
            e.size_bytes as i64,
            i64::from(e.pinned),
            e.now_ms,
        ],
    )?;
    Ok(CacheEntryId(conn.last_insert_rowid()))
}

pub fn set_pinned(conn: &Connection, id: CacheEntryId, pinned: bool) -> DbResult<()> {
    conn.execute(
        "UPDATE cache_entries SET pinned = ?1 WHERE id = ?2",
        params![i64::from(pinned), id.0],
    )?;
    Ok(())
}

pub fn touch_batch(conn: &Connection, entries: &[(CacheEntryId, i64)]) -> DbResult<()> {
    let mut stmt =
        conn.prepare_cached("UPDATE cache_entries SET last_access_at = ?1 WHERE id = ?2")?;
    for &(id, ts) in entries {
        stmt.execute(params![ts, id.0])?;
    }
    Ok(())
}

pub fn usage(conn: &Connection, limit_bytes: u64) -> DbResult<CacheUsage> {
    let (pinned, evictable): (i64, i64) = conn.query_row(
        "SELECT
            COALESCE(SUM(CASE WHEN pinned = 1 THEN size_bytes ELSE 0 END), 0),
            COALESCE(SUM(CASE WHEN pinned = 0 THEN size_bytes ELSE 0 END), 0)
         FROM cache_entries",
        [],
        |r| Ok((r.get(0)?, r.get(1)?)),
    )?;
    Ok(CacheUsage {
        total_bytes: (pinned + evictable) as u64,
        pinned_bytes: pinned as u64,
        evictable_bytes: evictable as u64,
        limit_bytes,
    })
}

/// Lists oldest unpinned entries (`pinned = 0`) for LRU eviction.
pub fn select_evictable_lru(conn: &Connection, limit: u32) -> DbResult<Vec<EvictionCandidate>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, path, size_bytes
         FROM cache_entries
         WHERE pinned = 0
         ORDER BY last_access_at ASC
         LIMIT ?1",
    )?;
    let rows = stmt.query_map(params![i64::from(limit)], |r| {
        Ok(EvictionCandidate {
            id: CacheEntryId(r.get(0)?),
            path: r.get(1)?,
            size_bytes: r.get::<_, i64>(2)? as u64,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn delete(conn: &Connection, id: CacheEntryId) -> DbResult<bool> {
    let changed = conn.execute("DELETE FROM cache_entries WHERE id = ?1", params![id.0])?;
    Ok(changed > 0)
}
