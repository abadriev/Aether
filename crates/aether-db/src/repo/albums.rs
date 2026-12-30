use aether_domain::{AlbumId, AlbumRow, AlbumSort, ArtistId, ArtworkId, normalize};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::{DbResult, map_rusqlite_err};

pub fn upsert(
    conn: &Connection,
    title: &str,
    album_artist_id: Option<ArtistId>,
    year: Option<i32>,
    artwork_id: Option<ArtworkId>,
    now_ms: i64,
) -> DbResult<AlbumId> {
    let title_norm = normalize::for_search(title);
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM albums WHERE title_norm = ?1 AND IFNULL(album_artist_id, 0) = IFNULL(?2, 0)",
            params![title_norm, album_artist_id.map(|id| id.0)],
            |r| Ok(AlbumId(r.get(0)?)),
        )
        .optional()?
    {
        if artwork_id.is_some() || year.is_some() {
            conn.execute(
                "UPDATE albums
                 SET year = COALESCE(year, ?1), artwork_id = COALESCE(artwork_id, ?2)
                 WHERE id = ?3",
                params![year.map(i64::from), artwork_id.map(|id| id.0), existing.0],
            )?;
        }
        return Ok(existing);
    }

    conn.execute(
        "INSERT INTO albums (title, title_norm, album_artist_id, year, artwork_id, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            title,
            title_norm,
            album_artist_id.map(|id| id.0),
            year.map(i64::from),
            artwork_id.map(|id| id.0),
            now_ms,
        ],
    )?;
    Ok(AlbumId(conn.last_insert_rowid()))
}

pub fn list(
    conn: &Connection,
    sort: AlbumSort,
    start: u32,
    count: u16,
) -> DbResult<(u32, Vec<AlbumRow>)> {
    let total: i64 = conn.query_row("SELECT COUNT(*) FROM albums", [], |r| r.get(0))?;
    let order = match sort {
        AlbumSort::Title => "al.title_norm ASC, al.id ASC",
        AlbumSort::YearDesc => "IFNULL(al.year, 0) DESC, al.title_norm ASC",
        AlbumSort::AddedDesc => "al.created_at DESC, al.id DESC",
    };
    let sql = format!(
        "SELECT al.id, al.title, al.album_artist_id, ar.name, al.year,
                (SELECT COUNT(*) FROM tracks t WHERE t.album_id = al.id AND t.in_library = 1),
                aw.thumb_small_path
         FROM albums al
         LEFT JOIN artists ar ON ar.id = al.album_artist_id
         LEFT JOIN artworks aw ON aw.id = al.artwork_id
         ORDER BY {order}
         LIMIT ?1 OFFSET ?2"
    );
    let mut stmt = conn.prepare(&sql).map_err(map_rusqlite_err)?;
    let rows = stmt
        .query_map(
            params![i64::from(count.clamp(1, 256)), i64::from(start)],
            |r| {
                Ok(AlbumRow {
                    id: AlbumId(r.get(0)?),
                    title: r.get(1)?,
                    artist_id: r.get::<_, Option<i64>>(2)?.map(ArtistId),
                    artist_name: r.get(3)?,
                    year: r.get::<_, Option<i64>>(4)?.map(|v| v as i32),
                    track_count: r.get::<_, i64>(5)? as u32,
                    artwork_thumb: r.get(6)?,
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

pub fn search_prefix(conn: &Connection, text: &str, limit: u16) -> DbResult<Vec<AlbumRow>> {
    let norm = normalize::for_search(text);
    if norm.is_empty() {
        return Ok(Vec::new());
    }
    let pattern = format!("{norm}%");
    let mut stmt = conn
        .prepare_cached(
            "SELECT al.id, al.title, al.album_artist_id, ar.name, al.year,
                    (SELECT COUNT(*) FROM tracks t WHERE t.album_id = al.id AND t.in_library = 1),
                    aw.thumb_small_path
             FROM albums al
             LEFT JOIN artists ar ON ar.id = al.album_artist_id
             LEFT JOIN artworks aw ON aw.id = al.artwork_id
             WHERE al.title_norm LIKE ?1
             ORDER BY al.title_norm ASC
             LIMIT ?2",
        )
        .map_err(map_rusqlite_err)?;

    let rows = stmt
        .query_map(params![pattern, i64::from(limit.clamp(1, 100))], |r| {
            Ok(AlbumRow {
                id: AlbumId(r.get(0)?),
                title: r.get(1)?,
                artist_id: r.get::<_, Option<i64>>(2)?.map(ArtistId),
                artist_name: r.get(3)?,
                year: r.get::<_, Option<i64>>(4)?.map(|v| v as i32),
                track_count: r.get::<_, i64>(5)? as u32,
                artwork_thumb: r.get(6)?,
            })
        })
        .map_err(map_rusqlite_err)?;

    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(map_rusqlite_err)?);
    }
    Ok(out)
}
