use std::collections::HashMap;

use aether_domain::{
    AlbumId, ArtworkId, AudioFormat, Availability, FormatBadge, LocalSearchResult, Origin,
    TrackDetails, TrackId, TrackQuery, TrackRow, TrackScope, TrackSort, normalize,
};
use rusqlite::{Connection, OptionalExtension, Row, params, params_from_iter};

use crate::error::{DbError, DbResult, map_rusqlite_err};
use crate::fts::build_match_query;
use crate::repo::{albums, artists, media_files};

#[derive(Debug, Clone)]
pub struct NewTrack {
    pub title: String,
    pub artist_display: String,
    pub album_id: Option<AlbumId>,
    pub album_title_for_fts: Option<String>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub duration_ms: u32,
    pub isrc: Option<String>,
    pub origin: Origin,
    pub availability: Availability,
    pub in_library: bool,
    pub artwork_id: Option<ArtworkId>,
    pub replaygain_track_db: Option<f32>,
    pub replaygain_album_db: Option<f32>,
    pub now_ms: i64,
}

pub fn insert(conn: &Connection, t: &NewTrack) -> DbResult<TrackId> {
    let title_norm = normalize::for_search(&t.title);
    let artist_norm = normalize::for_search(&t.artist_display);
    let album_norm = t
        .album_title_for_fts
        .as_deref()
        .map(normalize::for_search)
        .unwrap_or_default();

    conn.execute(
        "INSERT INTO tracks (
            title, title_norm, artist_display, album_id, track_no, disc_no, year, genre,
            duration_ms, isrc, origin, availability, in_library, artwork_id,
            replaygain_track_db, replaygain_album_db, added_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17)",
        params![
            t.title,
            title_norm,
            t.artist_display,
            t.album_id.map(|id| id.0),
            t.track_no.map(i64::from),
            t.disc_no.map(i64::from),
            t.year.map(i64::from),
            t.genre,
            i64::from(t.duration_ms),
            t.isrc,
            t.origin.as_i64(),
            t.availability.as_i64(),
            i64::from(t.in_library),
            t.artwork_id.map(|id| id.0),
            t.replaygain_track_db.map(f64::from),
            t.replaygain_album_db.map(f64::from),
            t.now_ms,
        ],
    )?;

    let id = conn.last_insert_rowid();
    conn.execute(
        "INSERT INTO track_fts(rowid, title, artists, album) VALUES (?1, ?2, ?3, ?4)",
        params![id, title_norm, artist_norm, album_norm],
    )?;
    Ok(TrackId(id))
}

/// Inserts a slice of tracks using cached prepared statements; caller should wrap in a transaction.
pub fn insert_batch(conn: &Connection, batch: &[NewTrack]) -> DbResult<Vec<TrackId>> {
    let mut track_stmt = conn.prepare_cached(
        "INSERT INTO tracks (
            title, title_norm, artist_display, album_id, track_no, disc_no, year, genre,
            duration_ms, isrc, origin, availability, in_library, artwork_id,
            replaygain_track_db, replaygain_album_db, added_at, updated_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?17)",
    )?;
    let mut fts_stmt = conn.prepare_cached(
        "INSERT INTO track_fts(rowid, title, artists, album) VALUES (?1, ?2, ?3, ?4)",
    )?;

    let mut ids = Vec::with_capacity(batch.len());
    for t in batch {
        let title_norm = normalize::for_search(&t.title);
        let artist_norm = normalize::for_search(&t.artist_display);
        let album_norm = t
            .album_title_for_fts
            .as_deref()
            .map(normalize::for_search)
            .unwrap_or_default();

        track_stmt.execute(params![
            t.title,
            title_norm,
            t.artist_display,
            t.album_id.map(|id| id.0),
            t.track_no.map(i64::from),
            t.disc_no.map(i64::from),
            t.year.map(i64::from),
            t.genre,
            i64::from(t.duration_ms),
            t.isrc,
            t.origin.as_i64(),
            t.availability.as_i64(),
            i64::from(t.in_library),
            t.artwork_id.map(|id| id.0),
            t.replaygain_track_db.map(f64::from),
            t.replaygain_album_db.map(f64::from),
            t.now_ms,
        ])?;
        let id = conn.last_insert_rowid();
        fts_stmt.execute(params![id, title_norm, artist_norm, album_norm])?;
        ids.push(TrackId(id));
    }
    Ok(ids)
}

pub fn find_duplicate_match(
    conn: &Connection,
    isrc: Option<&str>,
    title: &str,
    artist_display: &str,
    album_id: Option<AlbumId>,
    duration_ms: u32,
) -> DbResult<Option<TrackId>> {
    if let Some(code) = isrc
        && !code.trim().is_empty()
        && let Some(id) = conn
            .query_row(
                "SELECT id FROM tracks WHERE isrc = ?1 LIMIT 1",
                params![code.trim()],
                |r| Ok(TrackId(r.get(0)?)),
            )
            .optional()?
    {
        return Ok(Some(id));
    }

    let title_norm = normalize::for_search(title);
    let artist_lower = artist_display.to_lowercase();
    let row = conn
        .query_row(
            "SELECT id FROM tracks
             WHERE title_norm = ?1
               AND LOWER(artist_display) = ?2
               AND IFNULL(album_id, 0) = IFNULL(?3, 0)
               AND (?4 = 0 OR duration_ms = 0 OR ABS(duration_ms - ?4) <= 3000)
             LIMIT 1",
            params![
                title_norm,
                artist_lower,
                album_id.map(|id| id.0),
                i64::from(duration_ms),
            ],
            |r| Ok(TrackId(r.get(0)?)),
        )
        .optional()?;
    Ok(row)
}

pub fn enrich_on_attach(
    conn: &Connection,
    id: TrackId,
    artwork_id: Option<ArtworkId>,
    year: Option<i32>,
    genre: Option<&str>,
    isrc: Option<&str>,
    now_ms: i64,
) -> DbResult<()> {
    conn.execute(
        "UPDATE tracks
         SET availability = 0,
             artwork_id = COALESCE(artwork_id, ?1),
             year = COALESCE(year, ?2),
             genre = COALESCE(genre, ?3),
             isrc = COALESCE(isrc, ?4),
             updated_at = ?5
         WHERE id = ?6",
        params![
            artwork_id.map(|a| a.0),
            year.map(i64::from),
            genre,
            isrc,
            now_ms,
            id.0,
        ],
    )?;
    Ok(())
}

pub fn update_availability(
    conn: &Connection,
    id: TrackId,
    availability: Availability,
    now_ms: i64,
) -> DbResult<()> {
    conn.execute(
        "UPDATE tracks SET availability = ?1, updated_at = ?2 WHERE id = ?3",
        params![availability.as_i64(), now_ms, id.0],
    )?;
    Ok(())
}

pub fn delete(conn: &Connection, id: TrackId) -> DbResult<bool> {
    conn.execute("DELETE FROM track_fts WHERE rowid = ?1", params![id.0])?;
    let changed = conn.execute("DELETE FROM tracks WHERE id = ?1", params![id.0])?;
    Ok(changed > 0)
}

pub fn count_library(conn: &Connection) -> DbResult<u32> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM tracks WHERE in_library = 1",
        [],
        |r| r.get(0),
    )?;
    Ok(n as u32)
}

/// Returns ordered `TrackId` snapshot for `ListHandle`.
pub fn open_list_ids(conn: &Connection, query: &TrackQuery) -> DbResult<Vec<TrackId>> {
    let fts_match = query.filter.as_deref().and_then(build_match_query);

    let mut sql = String::from("SELECT t.id FROM tracks t ");
    let mut joins = String::new();
    let mut wheres: Vec<&'static str> = Vec::new();
    let mut bind_vals: Vec<rusqlite::types::Value> = Vec::new();

    if matches!(query.sort, TrackSort::Album) {
        joins.push_str("LEFT JOIN albums al ON al.id = t.album_id ");
    }

    match query.scope {
        TrackScope::Library => {
            wheres.push("t.in_library = 1");
        }
        TrackScope::Offline => {
            wheres.push("t.in_library = 1 AND t.availability = 0");
        }
        TrackScope::Album(album_id) => {
            wheres.push("t.album_id = ?");
            bind_vals.push(album_id.0.into());
        }
        TrackScope::Artist(artist_id) => {
            joins.push_str("JOIN track_artists ta ON ta.track_id = t.id ");
            wheres.push("ta.artist_id = ?");
            bind_vals.push(artist_id.0.into());
        }
        TrackScope::Playlist(playlist_id) => {
            joins.push_str("JOIN playlist_items pi ON pi.track_id = t.id ");
            wheres.push("pi.playlist_id = ?");
            bind_vals.push(playlist_id.0.into());
        }
    }

    if let Some(m) = fts_match {
        joins.push_str("JOIN track_fts fts ON fts.rowid = t.id ");
        wheres.push("track_fts MATCH ?");
        bind_vals.push(m.into());
    }

    sql.push_str(&joins);
    if !wheres.is_empty() {
        sql.push_str("WHERE ");
        sql.push_str(&wheres.join(" AND "));
        sql.push(' ');
    }

    let order_clause = match query.scope {
        TrackScope::Playlist(_) => "ORDER BY pi.sort_key ASC",
        TrackScope::Album(_) if matches!(query.sort, TrackSort::AddedDesc) => {
            "ORDER BY IFNULL(t.disc_no, 1) ASC, IFNULL(t.track_no, 0) ASC, t.title_norm ASC"
        }
        _ => match query.sort {
            TrackSort::AddedDesc => "ORDER BY t.added_at DESC, t.id DESC",
            TrackSort::Title => "ORDER BY t.title_norm ASC, t.id ASC",
            TrackSort::Artist => "ORDER BY LOWER(t.artist_display) ASC, t.title_norm ASC",
            TrackSort::Album => {
                "ORDER BY IFNULL(al.title_norm, '') ASC, IFNULL(t.disc_no, 1) ASC, IFNULL(t.track_no, 0) ASC"
            }
            TrackSort::Duration => "ORDER BY t.duration_ms DESC, t.id ASC",
        },
    };
    sql.push_str(order_clause);

    let mut stmt = conn.prepare(&sql).map_err(map_rusqlite_err)?;
    let rows = stmt
        .query_map(params_from_iter(bind_vals), |r| Ok(TrackId(r.get(0)?)))
        .map_err(map_rusqlite_err)?;

    let mut ids = Vec::new();
    for id in rows {
        ids.push(id.map_err(map_rusqlite_err)?);
    }
    Ok(ids)
}

/// Fetches `TrackRow`s for a slice of IDs (bounded window, e.g. <= 256), preserving exact input order.
pub fn fetch_rows_by_ids(conn: &Connection, ids: &[TrackId]) -> DbResult<Vec<TrackRow>> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }

    let placeholders = std::iter::repeat_n("?", ids.len())
        .collect::<Vec<_>>()
        .join(",");
    let sql = format!(
        "SELECT
            t.id, t.title, t.artist_display, al.title, t.duration_ms,
            t.origin, t.availability, COALESCE(aw_t.thumb_small_path, aw_a.thumb_small_path),
            mf.file_ext, mf.codec, mf.is_lossless, mf.bit_depth, mf.sample_rate, mf.bitrate_kbps
         FROM tracks t
         LEFT JOIN albums al ON al.id = t.album_id
         LEFT JOIN artworks aw_t ON aw_t.id = t.artwork_id
         LEFT JOIN artworks aw_a ON aw_a.id = al.artwork_id
         LEFT JOIN media_files mf ON mf.id = (
             SELECT id FROM media_files
             WHERE track_id = t.id
             ORDER BY quality_rank DESC, kind ASC
             LIMIT 1
         )
         WHERE t.id IN ({placeholders})"
    );

    let mut stmt = conn.prepare(&sql).map_err(map_rusqlite_err)?;
    let params = ids.iter().map(|id| id.0);
    let mut map: HashMap<TrackId, TrackRow> = HashMap::with_capacity(ids.len());

    let iter = stmt
        .query_map(params_from_iter(params), row_to_track_row)
        .map_err(map_rusqlite_err)?;
    for row in iter {
        let tr = row.map_err(map_rusqlite_err)?;
        map.insert(tr.id, tr);
    }

    let mut ordered = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(tr) = map.get(id) {
            ordered.push(tr.clone());
        }
    }
    Ok(ordered)
}

pub fn get_details(conn: &Connection, id: TrackId) -> DbResult<TrackDetails> {
    let mut rows = fetch_rows_by_ids(conn, &[id])?;
    let row = rows.pop().ok_or(DbError::NotFound)?;

    let extra = conn
        .query_row(
            "SELECT
                t.album_id, t.track_no, t.disc_no, t.year, t.genre, t.isrc,
                t.replaygain_track_db, t.replaygain_album_db, t.play_count,
                t.last_played_at, t.rating, t.added_at,
                COALESCE(aw_t.thumb_large_path, aw_a.thumb_large_path)
             FROM tracks t
             LEFT JOIN albums al ON al.id = t.album_id
             LEFT JOIN artworks aw_t ON aw_t.id = t.artwork_id
             LEFT JOIN artworks aw_a ON aw_a.id = al.artwork_id
             WHERE t.id = ?1",
            params![id.0],
            |r| {
                Ok((
                    r.get::<_, Option<i64>>(0)?.map(AlbumId),
                    r.get::<_, Option<i64>>(1)?.map(|v| v as u32),
                    r.get::<_, Option<i64>>(2)?.map(|v| v as u32),
                    r.get::<_, Option<i64>>(3)?.map(|v| v as i32),
                    r.get::<_, Option<String>>(4)?,
                    r.get::<_, Option<String>>(5)?,
                    r.get::<_, Option<f64>>(6)?.map(|v| v as f32),
                    r.get::<_, Option<f64>>(7)?.map(|v| v as f32),
                    r.get::<_, i64>(8)? as u32,
                    r.get::<_, Option<i64>>(9)?,
                    r.get::<_, Option<i64>>(10)?.map(|v| v as u8),
                    r.get::<_, i64>(11)?,
                    r.get::<_, Option<String>>(12)?,
                ))
            },
        )
        .optional()
        .map_err(map_rusqlite_err)?
        .ok_or(DbError::NotFound)?;

    let files = media_files::list_for_track(conn, id)?;
    Ok(TrackDetails {
        row,
        album_id: extra.0,
        track_no: extra.1,
        disc_no: extra.2,
        year: extra.3,
        genre: extra.4,
        isrc: extra.5,
        replaygain_track_db: extra.6,
        replaygain_album_db: extra.7,
        play_count: extra.8,
        last_played_at: extra.9,
        rating: extra.10,
        added_at: extra.11,
        artwork_large: extra.12,
        media_files: files,
    })
}

/// Runs FTS5 prefix search ranked by `bm25(track_fts, 10.0, 5.0, 2.0)`.
pub fn search_track_ids_fts(conn: &Connection, text: &str, limit: u16) -> DbResult<Vec<TrackId>> {
    let Some(match_expr) = build_match_query(text) else {
        return Ok(Vec::new());
    };
    let limit = i64::from(limit.clamp(1, 500));

    let mut stmt = conn
        .prepare_cached(
            "SELECT rowid
             FROM track_fts
             WHERE track_fts MATCH ?1
             ORDER BY bm25(track_fts, 10.0, 5.0, 2.0)
             LIMIT ?2",
        )
        .map_err(map_rusqlite_err)?;

    let iter = stmt
        .query_map(params![match_expr, limit], |r| Ok(TrackId(r.get(0)?)))
        .map_err(map_rusqlite_err)?;

    let mut ids = Vec::new();
    for id in iter {
        ids.push(id.map_err(map_rusqlite_err)?);
    }
    Ok(ids)
}

pub fn search_local(conn: &Connection, text: &str, limit: u16) -> DbResult<LocalSearchResult> {
    let track_ids = search_track_ids_fts(conn, text, limit)?;
    let tracks = fetch_rows_by_ids(conn, &track_ids)?;
    let sub_limit = limit.min(20);
    let found_albums = albums::search_prefix(conn, text, sub_limit)?;
    let found_artists = artists::search_prefix(conn, text, sub_limit)?;
    Ok(LocalSearchResult {
        tracks,
        albums: found_albums,
        artists: found_artists,
    })
}

pub fn increment_play_count(conn: &Connection, id: TrackId, now_ms: i64) -> DbResult<()> {
    conn.execute(
        "UPDATE tracks SET play_count = play_count + 1, last_played_at = ?1 WHERE id = ?2",
        params![now_ms, id.0],
    )?;
    Ok(())
}

/// Removes local media files belonging to `root_id` and cleans up tracks left with no files.
pub fn remove_root_media(conn: &Connection, root_id: aether_domain::RootId) -> DbResult<u64> {
    let affected_tracks: Vec<i64> = {
        let mut stmt = conn.prepare_cached(
            "SELECT DISTINCT track_id FROM media_files WHERE kind = 0 AND root_id = ?1",
        )?;
        let rows = stmt.query_map(params![root_id.0], |r| r.get(0))?;
        let mut out = Vec::new();
        for r in rows {
            out.push(r?);
        }
        out
    };
    conn.execute(
        "DELETE FROM media_files WHERE kind = 0 AND root_id = ?1",
        params![root_id.0],
    )?;
    let mut removed_tracks = 0u64;
    for tid in affected_tracks {
        let remaining: i64 = conn.query_row(
            "SELECT COUNT(*) FROM media_files WHERE track_id = ?1",
            params![tid],
            |r| r.get(0),
        )?;
        if remaining == 0 {
            conn.execute("DELETE FROM track_fts WHERE rowid = ?1", params![tid])?;
            conn.execute("DELETE FROM tracks WHERE id = ?1", params![tid])?;
            removed_tracks += 1;
        }
    }
    Ok(removed_tracks)
}

pub(crate) fn row_to_track_row(r: &Row<'_>) -> rusqlite::Result<TrackRow> {
    let origin_raw: i64 = r.get(5)?;
    let avail_raw: i64 = r.get(6)?;
    let origin = Origin::from_i64(origin_raw).unwrap_or(Origin::Local);
    let availability = Availability::from_i64(avail_raw).unwrap_or(Availability::Unavailable);

    let file_ext: Option<String> = r.get(8)?;
    let codec: Option<String> = r.get(9)?;
    let format_badge = match (file_ext, codec) {
        (Some(ext), Some(c)) => {
            let is_lossless: i64 = r.get::<_, Option<i64>>(10)?.unwrap_or(0);
            let bit_depth: Option<u8> = r.get::<_, Option<i64>>(11)?.map(|v| v as u8);
            let sample_rate_hz: Option<u32> = r.get::<_, Option<i64>>(12)?.map(|v| v as u32);
            let bitrate_kbps: Option<u16> = r.get::<_, Option<i64>>(13)?.map(|v| v as u16);
            Some(FormatBadge {
                format: AudioFormat::from_codec(&c),
                file_ext: ext,
                is_lossless: is_lossless != 0,
                bit_depth,
                sample_rate_hz,
                bitrate_kbps,
            })
        }
        _ => None,
    };

    Ok(TrackRow {
        id: TrackId(r.get(0)?),
        title: r.get(1)?,
        artist_display: r.get(2)?,
        album_title: r.get(3)?,
        duration_ms: r.get::<_, i64>(4)? as u32,
        origin,
        availability,
        format_badge,
        artwork_thumb: r.get(7)?,
    })
}
