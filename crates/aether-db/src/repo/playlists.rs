use aether_domain::{
    PlaylistId, PlaylistItemId, PlaylistItemRow, PlaylistKind, PlaylistRow, TrackId,
    fractional_index,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{DbError, DbResult, map_rusqlite_err};
use crate::repo::tracks;

pub fn create(
    conn: &Connection,
    name: &str,
    kind: PlaylistKind,
    now_ms: i64,
) -> DbResult<PlaylistId> {
    conn.execute(
        "INSERT INTO playlists (name, kind, created_at, updated_at) VALUES (?1, ?2, ?3, ?3)",
        params![name, kind.as_i64(), now_ms],
    )?;
    Ok(PlaylistId(conn.last_insert_rowid()))
}

pub fn rename(conn: &Connection, id: PlaylistId, name: &str, now_ms: i64) -> DbResult<()> {
    let changed = conn.execute(
        "UPDATE playlists SET name = ?1, updated_at = ?2 WHERE id = ?3",
        params![name, now_ms, id.0],
    )?;
    if changed == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub fn delete(conn: &Connection, id: PlaylistId) -> DbResult<()> {
    let changed = conn.execute("DELETE FROM playlists WHERE id = ?1", params![id.0])?;
    if changed == 0 {
        return Err(DbError::NotFound);
    }
    Ok(())
}

pub fn list(conn: &Connection) -> DbResult<Vec<PlaylistRow>> {
    let mut stmt = conn.prepare_cached(
        "SELECT p.id, p.name, p.kind, p.track_count, p.duration_ms, aw.thumb_small_path, p.updated_at
         FROM playlists p
         LEFT JOIN artworks aw ON aw.id = p.artwork_id
         ORDER BY p.updated_at DESC, p.id DESC",
    )?;
    let iter = stmt.query_map([], |r| {
        Ok(PlaylistRow {
            id: PlaylistId(r.get(0)?),
            name: r.get(1)?,
            kind: PlaylistKind::from_i64(r.get(2)?).unwrap_or(PlaylistKind::Manual),
            track_count: r.get::<_, i64>(3)? as u32,
            duration_ms: r.get::<_, i64>(4)? as u64,
            artwork_thumb: r.get(5)?,
            updated_at: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for row in iter {
        out.push(row?);
    }
    Ok(out)
}

pub fn add_tracks(
    conn: &Connection,
    playlist_id: PlaylistId,
    track_ids: &[TrackId],
    before: Option<PlaylistItemId>,
    now_ms: i64,
) -> DbResult<Vec<PlaylistItemId>> {
    if track_ids.is_empty() {
        return Ok(Vec::new());
    }

    let (mut prev_key, next_key) = neighbor_keys(conn, playlist_id, before)?;
    let mut inserted = Vec::with_capacity(track_ids.len());
    {
        let mut stmt = conn.prepare_cached(
            "INSERT INTO playlist_items (playlist_id, track_id, sort_key, added_at)
             VALUES (?1, ?2, ?3, ?4)",
        )?;
        for &tid in track_ids {
            let key = fractional_index::between(prev_key.as_deref(), next_key.as_deref());
            stmt.execute(params![playlist_id.0, tid.0, key, now_ms])?;
            inserted.push(PlaylistItemId(conn.last_insert_rowid()));
            prev_key = Some(key);
        }
    }
    refresh_totals(conn, playlist_id, now_ms)?;
    Ok(inserted)
}

pub fn move_items(
    conn: &Connection,
    playlist_id: PlaylistId,
    items: &[PlaylistItemId],
    before: Option<PlaylistItemId>,
    now_ms: i64,
) -> DbResult<()> {
    if items.is_empty() {
        return Ok(());
    }
    let (mut prev_key, next_key) = neighbor_keys(conn, playlist_id, before)?;
    {
        let mut stmt = conn.prepare_cached(
            "UPDATE playlist_items SET sort_key = ?1 WHERE id = ?2 AND playlist_id = ?3",
        )?;
        for &item_id in items {
            let key = fractional_index::between(prev_key.as_deref(), next_key.as_deref());
            stmt.execute(params![key, item_id.0, playlist_id.0])?;
            prev_key = Some(key);
        }
    }
    conn.execute(
        "UPDATE playlists SET updated_at = ?1 WHERE id = ?2",
        params![now_ms, playlist_id.0],
    )?;
    Ok(())
}

pub fn remove_items(
    conn: &Connection,
    playlist_id: PlaylistId,
    items: &[PlaylistItemId],
    now_ms: i64,
) -> DbResult<()> {
    {
        let mut stmt =
            conn.prepare_cached("DELETE FROM playlist_items WHERE id = ?1 AND playlist_id = ?2")?;
        for &item_id in items {
            stmt.execute(params![item_id.0, playlist_id.0])?;
        }
    }
    refresh_totals(conn, playlist_id, now_ms)?;
    Ok(())
}

pub fn list_items(
    conn: &Connection,
    playlist_id: PlaylistId,
    start: u32,
    count: u16,
) -> DbResult<Vec<PlaylistItemRow>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT pi.id, pi.sort_key, pi.added_at, pi.track_id
             FROM playlist_items pi
             WHERE pi.playlist_id = ?1
             ORDER BY pi.sort_key ASC
             LIMIT ?2 OFFSET ?3",
        )
        .map_err(map_rusqlite_err)?;

    let raw: Vec<(PlaylistItemId, String, i64, TrackId)> = stmt
        .query_map(
            params![
                playlist_id.0,
                i64::from(count.clamp(1, 256)),
                i64::from(start)
            ],
            |r| {
                Ok((
                    PlaylistItemId(r.get(0)?),
                    r.get(1)?,
                    r.get(2)?,
                    TrackId(r.get(3)?),
                ))
            },
        )
        .map_err(map_rusqlite_err)?
        .collect::<Result<_, _>>()
        .map_err(map_rusqlite_err)?;

    let tids: Vec<TrackId> = raw.iter().map(|x| x.3).collect();
    let rows = tracks::fetch_rows_by_ids(conn, &tids)?;
    let out = raw
        .into_iter()
        .zip(rows)
        .map(
            |((item_id, sort_key, added_at, _), track)| PlaylistItemRow {
                item_id,
                sort_key,
                added_at,
                track,
            },
        )
        .collect();
    Ok(out)
}

fn neighbor_keys(
    conn: &Connection,
    playlist_id: PlaylistId,
    before: Option<PlaylistItemId>,
) -> DbResult<(Option<String>, Option<String>)> {
    if let Some(before_id) = before {
        let next_key: String = conn
            .query_row(
                "SELECT sort_key FROM playlist_items WHERE id = ?1 AND playlist_id = ?2",
                params![before_id.0, playlist_id.0],
                |r| r.get(0),
            )
            .optional()?
            .ok_or(DbError::NotFound)?;

        let prev_key: Option<String> = conn
            .query_row(
                "SELECT sort_key FROM playlist_items
                 WHERE playlist_id = ?1 AND sort_key < ?2
                 ORDER BY sort_key DESC
                 LIMIT 1",
                params![playlist_id.0, next_key],
                |r| r.get(0),
            )
            .optional()?;
        Ok((prev_key, Some(next_key)))
    } else {
        let last_key: Option<String> = conn
            .query_row(
                "SELECT sort_key FROM playlist_items
                 WHERE playlist_id = ?1
                 ORDER BY sort_key DESC
                 LIMIT 1",
                params![playlist_id.0],
                |r| r.get(0),
            )
            .optional()?;
        Ok((last_key, None))
    }
}

fn refresh_totals(conn: &Connection, playlist_id: PlaylistId, now_ms: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE playlists
         SET track_count = (SELECT COUNT(*) FROM playlist_items WHERE playlist_id = ?1),
             duration_ms = (
                 SELECT COALESCE(SUM(t.duration_ms), 0)
                 FROM playlist_items pi
                 JOIN tracks t ON t.id = pi.track_id
                 WHERE pi.playlist_id = ?1
             ),
             updated_at = ?2
         WHERE id = ?1",
        params![playlist_id.0, now_ms],
    )?;
    Ok(())
}
