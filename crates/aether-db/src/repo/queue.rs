use aether_domain::{
    QueueItemId, QueueItemRow, QueueOrigin, QueueOriginKind, TrackId, fractional_index,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{DbError, DbResult, map_rusqlite_err};
use crate::repo::tracks;

pub fn clear(conn: &Connection) -> DbResult<()> {
    conn.execute("DELETE FROM queue_items", [])?;
    Ok(())
}

pub fn replace_all(
    conn: &Connection,
    track_ids: &[TrackId],
    origin: QueueOrigin,
) -> DbResult<Vec<QueueItemId>> {
    clear(conn)?;
    append(conn, track_ids, false, origin)
}

pub fn append(
    conn: &Connection,
    track_ids: &[TrackId],
    is_priority: bool,
    origin: QueueOrigin,
) -> DbResult<Vec<QueueItemId>> {
    if track_ids.is_empty() {
        return Ok(Vec::new());
    }
    let mut last_key: Option<String> = conn
        .query_row(
            "SELECT sort_key FROM queue_items ORDER BY sort_key DESC LIMIT 1",
            [],
            |r| r.get(0),
        )
        .optional()?;

    let mut ids = Vec::with_capacity(track_ids.len());
    let mut stmt = conn.prepare_cached(
        "INSERT INTO queue_items (track_id, sort_key, is_priority, origin_kind, origin_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for &tid in track_ids {
        let key = fractional_index::between(last_key.as_deref(), None);
        stmt.execute(params![
            tid.0,
            key,
            i64::from(is_priority),
            origin.kind.as_i64(),
            origin.id,
        ])?;
        ids.push(QueueItemId(conn.last_insert_rowid()));
        last_key = Some(key);
    }
    Ok(ids)
}

pub fn move_item(
    conn: &Connection,
    item_id: QueueItemId,
    before: Option<QueueItemId>,
) -> DbResult<()> {
    let (prev_key, next_key) = if let Some(before_id) = before {
        let next: String = conn
            .query_row(
                "SELECT sort_key FROM queue_items WHERE id = ?1",
                params![before_id.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(DbError::NotFound)?;
        let prev: Option<String> = conn
            .query_row(
                "SELECT sort_key FROM queue_items WHERE sort_key < ?1 ORDER BY sort_key DESC LIMIT 1",
                params![next],
                |r| r.get(0),
            )
            .optional()?;
        (prev, Some(next))
    } else {
        let last: Option<String> = conn
            .query_row(
                "SELECT sort_key FROM queue_items ORDER BY sort_key DESC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        (last, None)
    };

    let new_key = fractional_index::between(prev_key.as_deref(), next_key.as_deref());
    let changed = conn.execute(
        "UPDATE queue_items SET sort_key = ?1 WHERE id = ?2",
        params![new_key, item_id.0],
    )?;
    if changed == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub fn remove(conn: &Connection, items: &[QueueItemId]) -> DbResult<()> {
    let mut stmt = conn.prepare_cached("DELETE FROM queue_items WHERE id = ?1")?;
    for &id in items {
        stmt.execute(params![id.0])?;
    }
    Ok(())
}

pub fn len(conn: &Connection) -> DbResult<u32> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM queue_items", [], |r| r.get(0))?;
    Ok(n as u32)
}

/// Inserts tracks immediately after `after_item_id` (or at the head if `None`).
pub fn insert_after(
    conn: &Connection,
    after_item_id: Option<QueueItemId>,
    track_ids: &[TrackId],
    is_priority: bool,
    origin: QueueOrigin,
) -> DbResult<Vec<QueueItemId>> {
    if track_ids.is_empty() {
        return Ok(Vec::new());
    }
    let (mut prev_key, next_key): (Option<String>, Option<String>) = if let Some(after_id) =
        after_item_id
    {
        let anchor_key: Option<String> = conn
            .query_row(
                "SELECT sort_key FROM queue_items WHERE id = ?1",
                params![after_id.0],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(ak) = anchor_key {
            let next: Option<String> = conn
                .query_row(
                    "SELECT sort_key FROM queue_items WHERE sort_key > ?1 ORDER BY sort_key ASC LIMIT 1",
                    params![ak],
                    |r| r.get(0),
                )
                .optional()?;
            (Some(ak), next)
        } else {
            let first: Option<String> = conn
                .query_row(
                    "SELECT sort_key FROM queue_items ORDER BY sort_key ASC LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .optional()?;
            (None, first)
        }
    } else {
        let first: Option<String> = conn
            .query_row(
                "SELECT sort_key FROM queue_items ORDER BY sort_key ASC LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        (None, first)
    };

    let mut ids = Vec::with_capacity(track_ids.len());
    let mut stmt = conn.prepare_cached(
        "INSERT INTO queue_items (track_id, sort_key, is_priority, origin_kind, origin_id)
         VALUES (?1, ?2, ?3, ?4, ?5)",
    )?;
    for &tid in track_ids {
        let key = fractional_index::between(prev_key.as_deref(), next_key.as_deref());
        stmt.execute(params![
            tid.0,
            key,
            i64::from(is_priority),
            origin.kind.as_i64(),
            origin.id,
        ])?;
        ids.push(QueueItemId(conn.last_insert_rowid()));
        prev_key = Some(key);
    }
    Ok(ids)
}

/// Returns the ordered `(QueueItemId, TrackId)` pairs of the entire queue.
pub fn list_entries(conn: &Connection, shuffled: bool) -> DbResult<Vec<(QueueItemId, TrackId)>> {
    let order = if shuffled {
        "COALESCE(shuffle_key, sort_key) ASC"
    } else {
        "sort_key ASC"
    };
    let sql = format!("SELECT id, track_id FROM queue_items ORDER BY {order}");
    let mut stmt = conn.prepare(&sql).map_err(map_rusqlite_err)?;
    let iter = stmt
        .query_map([], |r| Ok((QueueItemId(r.get(0)?), TrackId(r.get(1)?))))
        .map_err(map_rusqlite_err)?;
    let mut out = Vec::new();
    for r in iter {
        out.push(r.map_err(map_rusqlite_err)?);
    }
    Ok(out)
}

/// Persists shuffle keys for all queue items (`None` clears shuffle_key).
pub fn set_shuffle_keys(conn: &Connection, keys: &[(QueueItemId, Option<String>)]) -> DbResult<()> {
    let mut stmt = conn.prepare_cached("UPDATE queue_items SET shuffle_key = ?1 WHERE id = ?2")?;
    for (id, key) in keys {
        stmt.execute(params![key.as_deref(), id.0])?;
    }
    Ok(())
}

pub fn window(
    conn: &Connection,
    shuffled: bool,
    start: u32,
    count: u16,
) -> DbResult<Vec<QueueItemRow>> {
    let order = if shuffled {
        "COALESCE(shuffle_key, sort_key) ASC"
    } else {
        "sort_key ASC"
    };
    let sql = format!(
        "SELECT id, track_id, is_priority, origin_kind, origin_id
         FROM queue_items
         ORDER BY {order}
         LIMIT ?1 OFFSET ?2"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_rusqlite_err)?;
    let raw: Vec<(QueueItemId, TrackId, bool, QueueOrigin)> = stmt
        .query_map(
            params![i64::from(count.clamp(1, 256)), i64::from(start)],
            |r| {
                Ok((
                    QueueItemId(r.get(0)?),
                    TrackId(r.get(1)?),
                    r.get::<_, i64>(2)? != 0,
                    QueueOrigin {
                        kind: QueueOriginKind::from_i64(r.get(3)?)
                            .unwrap_or(QueueOriginKind::Manual),
                        id: r.get(4)?,
                    },
                ))
            },
        )
        .map_err(map_rusqlite_err)?
        .collect::<Result<_, _>>()
        .map_err(map_rusqlite_err)?;

    let tids: Vec<TrackId> = raw.iter().map(|x| x.1).collect();
    let rows = tracks::fetch_rows_by_ids(conn, &tids)?;
    Ok(raw
        .into_iter()
        .zip(rows)
        .map(|((id, _, is_priority, origin), track)| QueueItemRow {
            id,
            is_priority,
            origin,
            track,
        })
        .collect())
}
