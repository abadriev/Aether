use aether_domain::{
    AudioFormat, MediaFileId, MediaFileInfo, MediaFileKind, RootId, TrackId, compute_quality_rank,
};
use rusqlite::{Connection, OptionalExtension, Row, params};

use crate::error::{DbResult, map_rusqlite_err};

#[derive(Debug, Clone)]
pub struct NewMediaFile {
    pub track_id: TrackId,
    pub kind: MediaFileKind,
    pub root_id: Option<RootId>,
    pub path: String,
    pub size_bytes: u64,
    pub mtime_ns: i64,
    pub partial_hash: Option<Vec<u8>>,
    pub file_ext: String,
    pub codec: String,
    pub container: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u16>,
    pub scanned_at: i64,
}

pub fn insert(conn: &Connection, f: &NewMediaFile) -> DbResult<MediaFileId> {
    let format = AudioFormat::from_codec(&f.codec);
    let is_lossless = format.is_lossless();
    let quality_rank = compute_quality_rank(format, f.bit_depth, f.sample_rate, f.bitrate_kbps);

    conn.execute(
        "INSERT INTO media_files (
            track_id, kind, root_id, path, size_bytes, mtime_ns, partial_hash,
            file_ext, codec, container, is_lossless, quality_rank,
            sample_rate, channels, bit_depth, bitrate_kbps, scanned_at
        ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)",
        params![
            f.track_id.0,
            f.kind.as_i64(),
            f.root_id.map(|id| id.0),
            f.path,
            f.size_bytes as i64,
            f.mtime_ns,
            f.partial_hash,
            f.file_ext.to_ascii_lowercase(),
            f.codec.to_ascii_lowercase(),
            f.container,
            i64::from(is_lossless),
            i64::from(quality_rank),
            f.sample_rate.map(i64::from),
            f.channels.map(i64::from),
            f.bit_depth.map(i64::from),
            f.bitrate_kbps.map(i64::from),
            f.scanned_at,
        ],
    )?;
    Ok(MediaFileId(conn.last_insert_rowid()))
}

/// Selects the highest-quality physical file for a track via `ix_media_files_track_best`.
/// Prefers FLAC > other lossless > high-bitrate lossy, and local files over cached copies.
pub fn best_for_track(conn: &Connection, track_id: TrackId) -> DbResult<Option<MediaFileInfo>> {
    conn.query_row(
        "SELECT id, track_id, kind, root_id, path, size_bytes, file_ext, codec, container,
                is_lossless, quality_rank, sample_rate, channels, bit_depth, bitrate_kbps
         FROM media_files
         WHERE track_id = ?1
         ORDER BY quality_rank DESC, kind ASC
         LIMIT 1",
        params![track_id.0],
        row_to_media_file,
    )
    .optional()
    .map_err(map_rusqlite_err)
}

pub fn list_for_track(conn: &Connection, track_id: TrackId) -> DbResult<Vec<MediaFileInfo>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, track_id, kind, root_id, path, size_bytes, file_ext, codec, container,
                    is_lossless, quality_rank, sample_rate, channels, bit_depth, bitrate_kbps
             FROM media_files
             WHERE track_id = ?1
             ORDER BY quality_rank DESC, kind ASC",
        )
        .map_err(map_rusqlite_err)?;
    let iter = stmt
        .query_map(params![track_id.0], row_to_media_file)
        .map_err(map_rusqlite_err)?;
    let mut out = Vec::new();
    for r in iter {
        out.push(r.map_err(map_rusqlite_err)?);
    }
    Ok(out)
}

pub fn find_by_path(
    conn: &Connection,
    root_id: Option<RootId>,
    rel_path: &str,
) -> DbResult<Option<(MediaFileId, u64, i64)>> {
    conn.query_row(
        "SELECT id, size_bytes, mtime_ns
         FROM media_files
         WHERE IFNULL(root_id, 0) = IFNULL(?1, 0) AND path = ?2",
        params![root_id.map(|id| id.0), rel_path],
        |r| {
            Ok((
                MediaFileId(r.get(0)?),
                r.get::<_, i64>(1)? as u64,
                r.get(2)?,
            ))
        },
    )
    .optional()
    .map_err(map_rusqlite_err)
}

pub fn find_by_partial_hash(
    conn: &Connection,
    hash: &[u8],
) -> DbResult<Option<(MediaFileId, TrackId)>> {
    conn.query_row(
        "SELECT id, track_id FROM media_files WHERE partial_hash = ?1 LIMIT 1",
        params![hash],
        |r| Ok((MediaFileId(r.get(0)?), TrackId(r.get(1)?))),
    )
    .optional()
    .map_err(map_rusqlite_err)
}

#[derive(Debug, Clone)]
pub struct StoredRootFile {
    pub id: MediaFileId,
    pub track_id: TrackId,
    pub path: String,
    pub size_bytes: u64,
    pub mtime_ns: i64,
    pub partial_hash: Option<Vec<u8>>,
}

pub fn list_for_root(conn: &Connection, root_id: RootId) -> DbResult<Vec<StoredRootFile>> {
    let mut stmt = conn
        .prepare_cached(
            "SELECT id, track_id, path, size_bytes, mtime_ns, partial_hash
             FROM media_files
             WHERE kind = 0 AND root_id = ?1",
        )
        .map_err(map_rusqlite_err)?;
    let rows = stmt
        .query_map(params![root_id.0], |r| {
            Ok(StoredRootFile {
                id: MediaFileId(r.get(0)?),
                track_id: TrackId(r.get(1)?),
                path: r.get(2)?,
                size_bytes: r.get::<_, i64>(3)? as u64,
                mtime_ns: r.get(4)?,
                partial_hash: r.get(5)?,
            })
        })
        .map_err(map_rusqlite_err)?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r.map_err(map_rusqlite_err)?);
    }
    Ok(out)
}

pub fn update_moved(
    conn: &Connection,
    id: MediaFileId,
    new_rel_path: &str,
    mtime_ns: i64,
    scanned_at: i64,
) -> DbResult<()> {
    conn.execute(
        "UPDATE media_files SET path = ?1, mtime_ns = ?2, scanned_at = ?3 WHERE id = ?4",
        params![new_rel_path, mtime_ns, scanned_at, id.0],
    )?;
    Ok(())
}

pub fn update_probed(conn: &Connection, id: MediaFileId, f: &NewMediaFile) -> DbResult<()> {
    let format = AudioFormat::from_codec(&f.codec);
    let is_lossless = format.is_lossless();
    let quality_rank = compute_quality_rank(format, f.bit_depth, f.sample_rate, f.bitrate_kbps);
    conn.execute(
        "UPDATE media_files
         SET size_bytes = ?1, mtime_ns = ?2, partial_hash = ?3,
             file_ext = ?4, codec = ?5, container = ?6,
             is_lossless = ?7, quality_rank = ?8,
             sample_rate = ?9, channels = ?10, bit_depth = ?11,
             bitrate_kbps = ?12, scanned_at = ?13
         WHERE id = ?14",
        params![
            f.size_bytes as i64,
            f.mtime_ns,
            f.partial_hash,
            f.file_ext.to_ascii_lowercase(),
            f.codec.to_ascii_lowercase(),
            f.container,
            i64::from(is_lossless),
            i64::from(quality_rank),
            f.sample_rate.map(i64::from),
            f.channels.map(i64::from),
            f.bit_depth.map(i64::from),
            f.bitrate_kbps.map(i64::from),
            f.scanned_at,
            id.0,
        ],
    )?;
    Ok(())
}

pub fn count_for_track(conn: &Connection, track_id: TrackId) -> DbResult<u32> {
    let n: i64 = conn.query_row(
        "SELECT COUNT(*) FROM media_files WHERE track_id = ?1",
        params![track_id.0],
        |r| r.get(0),
    )?;
    Ok(n as u32)
}

pub fn delete(conn: &Connection, id: MediaFileId) -> DbResult<bool> {
    let changed = conn.execute("DELETE FROM media_files WHERE id = ?1", params![id.0])?;
    Ok(changed > 0)
}

fn row_to_media_file(r: &Row<'_>) -> rusqlite::Result<MediaFileInfo> {
    let kind = MediaFileKind::from_i64(r.get(2)?).unwrap_or(MediaFileKind::Local);
    Ok(MediaFileInfo {
        id: MediaFileId(r.get(0)?),
        track_id: TrackId(r.get(1)?),
        kind,
        root_id: r.get::<_, Option<i64>>(3)?.map(RootId),
        path: r.get(4)?,
        size_bytes: r.get::<_, i64>(5)? as u64,
        file_ext: r.get(6)?,
        codec: r.get(7)?,
        container: r.get(8)?,
        is_lossless: r.get::<_, i64>(9)? != 0,
        quality_rank: r.get::<_, i64>(10)? as i32,
        sample_rate: r.get::<_, Option<i64>>(11)?.map(|v| v as u32),
        channels: r.get::<_, Option<i64>>(12)?.map(|v| v as u8),
        bit_depth: r.get::<_, Option<i64>>(13)?.map(|v| v as u8),
        bitrate_kbps: r.get::<_, Option<i64>>(14)?.map(|v| v as u16),
    })
}
