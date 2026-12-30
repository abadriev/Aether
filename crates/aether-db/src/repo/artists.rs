use aether_domain::{ArtistId, ArtistRole, ArtistRow, ArtworkId, TrackId, normalize};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{DbResult, map_rusqlite_err};

pub fn upsert(
    conn: &Connection,
    name: &str,
    sort_name: Option<&str>,
    artwork_id: Option<ArtworkId>,
    now_ms: i64,
) -> DbResult<ArtistId> {
    let name_norm = normalize::for_search(name);
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM artists WHERE name_norm = ?1",
            params![name_norm],
            |r| Ok(ArtistId(r.get(0)?)),
        )
        .optional()?
    {
        return Ok(existing);
    }

    conn.execute(
        "INSERT INTO artists (name, name_norm, sort_name, artwork_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5)",
        params![
            name,
            name_norm,
            sort_name,
            artwork_id.map(|id| id.0),
            now_ms
        ],
    )?;
    Ok(ArtistId(conn.last_insert_rowid()))
}

pub fn link_track(
    conn: &Connection,
    track_id: TrackId,
    artist_id: ArtistId,
    role: ArtistRole,
    position: u32,
) -> DbResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO track_artists (track_id, artist_id, role, position)
         VALUES (?1, ?2, ?3, ?4)",
        params![track_id.0, artist_id.0, role.as_i64(), i64::from(position)],
    )?;
    Ok(())
}

pub fn list(conn: &Connection, start: u32, count: u16) -> DbResult<(u32, Vec<ArtistRow>)> {
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM artists", [], |r| r.get(0))?;
    let mut stmt = conn
        .prepare_cached(
            "SELECT ar.id, ar.name,
                    (SELECT COUNT(*) FROM track_artists ta WHERE ta.artist_id = ar.id),
                    aw.thumb_small_path
             FROM artists ar
             LEFT JOIN artworks aw ON aw.id = ar.artwork_id
             ORDER BY ar.name_norm ASC
             LIMIT ?1 OFFSET ?2",
        )
        .map_err(map_rusqlite_err)?;

    let rows = stmt
        .query_map(
            params![i64::from(count.clamp(1, 256)), i64::from(start)],
            |r| {
                Ok(ArtistRow {
                    id: ArtistId(r.get(0)?),
                    name: r.get(1)?,
                    track_count: r.get::<_, i64>(2)? as u32,
                    artwork_thumb: r.get(3)?,
                })
            },
        )
        .map_err(map_rusqlite_err)?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(map_rusqlite_err)?);
    }
    Ok((total as u32, out))
}

pub fn search_prefix(conn: &Connection, text: &str, limit: u16) -> DbResult<Vec<ArtistRow>> {
    let norm = normalize::for_search(text);
    if norm.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = format!("{norm}%");
    let mut stmt = conn
        .prepare_cached(
            "SELECT ar.id, ar.name,
                    (SELECT COUNT(*) FROM track_artists ta WHERE ta.artist_id = ar.id),
                    aw.thumb_small_path
             FROM artists ar
             LEFT JOIN artworks aw ON aw.id = ar.artwork_id
             WHERE ar.name_norm LIKE ?1
             ORDER BY ar.name_norm ASC
             LIMIT ?2",
        )
        .map_err(map_rusqlite_err)?;

    let rows = stmt
        .query_map(params![pattern, i64::from(limit.clamp(1, 100))], |r| {
            Ok(ArtistRow {
                id: ArtistId(r.get(0)?),
                name: r.get(1)?,
                track_count: r.get::<_, i64>(2)? as u32,
                artwork_thumb: r.get(3)?,
            })
        })
        .map_err(map_rusqlite_err)?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(map_rusqlite_err)?);
    }
    Ok(out)
}
