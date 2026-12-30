use aether_domain::{RootId, RootLocation};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::DbResult;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryRootRow {
    pub id: RootId,
    pub path: String,
    pub bookmark: Option<Vec<u8>>,
    pub enabled: bool,
    pub watch: bool,
    pub last_scan_at: Option<i64>,
}

pub fn add(conn: &Connection, loc: &RootLocation) -> DbResult<RootId> {
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM library_roots WHERE path = ?1",
            params![loc.path],
            |r| Ok(RootId(r.get(0)?)),
        )
        .optional()?
    {
        return Ok(existing);
    }
    conn.execute(
        "INSERT INTO library_roots (path, bookmark) VALUES (?1, ?2)",
        params![loc.path, loc.bookmark],
    )?;
    Ok(RootId(conn.last_insert_rowid()))
}

pub fn remove(conn: &Connection, id: RootId) -> DbResult<bool> {
    let changed = conn.execute("DELETE FROM library_roots WHERE id = ?1", params![id.0])?;
    Ok(changed > 0)
}

pub fn list(conn: &Connection) -> DbResult<Vec<LibraryRootRow>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, path, bookmark, enabled, watch, last_scan_at FROM library_roots ORDER BY id ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok(LibraryRootRow {
            id: RootId(r.get(0)?),
            path: r.get(1)?,
            bookmark: r.get(2)?,
            enabled: r.get::<_, i64>(3)? != 0,
            watch: r.get::<_, i64>(4)? != 0,
            last_scan_at: r.get(5)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn mark_scanned(conn: &Connection, id: RootId, now_ms: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE library_roots SET last_scan_at = ?1 WHERE id = ?2",
        params![now_ms, id.0],
    )?;
    Ok(())
}
