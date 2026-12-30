use aether_domain::ArtworkId;
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::DbResult;

#[derive(Debug, Clone)]
pub struct NewArtwork {
    pub hash: Vec<u8>,
    pub mime: String,
    pub width: Option<u32>,
    pub height: Option<u32>,
    pub original_path: String,
    pub thumb_small_path: Option<String>,
    pub thumb_large_path: Option<String>,
    pub size_bytes: u64,
}

/// Deduplicates artworks by content hash (`blake3`): returns existing ID when hash matches.
pub fn upsert_by_hash(conn: &Connection, art: &NewArtwork) -> DbResult<ArtworkId> {
    if let Some(existing) = conn
        .query_row(
            "SELECT id FROM artworks WHERE hash = ?1",
            params![art.hash],
            |r| Ok(ArtworkId(r.get(0)?)),
        )
        .optional()?
    {
        return Ok(existing);
    }

    conn.execute(
        "INSERT INTO artworks (
            hash, mime, width, height, original_path, thumb_small_path, thumb_large_path, size_bytes
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            art.hash,
            art.mime,
            art.width.map(i64::from),
            art.height.map(i64::from),
            art.original_path,
            art.thumb_small_path,
            art.thumb_large_path,
            art.size_bytes as i64,
        ],
    )?;
    Ok(ArtworkId(conn.last_insert_rowid()))
}

pub fn list_all_hashes(conn: &Connection) -> DbResult<Vec<(ArtworkId, Vec<u8>)>> {
    let mut stmt = conn.prepare_cached("SELECT id, hash FROM artworks")?;
    let rows = stmt.query_map([], |r| Ok((ArtworkId(r.get(0)?), r.get(1)?)))?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}

pub fn count(conn: &Connection) -> DbResult<u32> {
    let n: i64 = conn.query_row("SELECT COUNT(*) FROM artworks", [], |r| r.get(0))?;
    Ok(n as u32)
}
