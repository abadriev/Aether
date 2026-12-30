use aether_domain::TrackId;
use rusqlite::{Connection, params};

use crate::error::DbResult;

pub fn record_play(
    conn: &Connection,
    track_id: TrackId,
    started_at: i64,
    played_ms: u64,
    completed: bool,
) -> DbResult<()> {
    conn.execute(
        "INSERT INTO play_history (track_id, started_at, played_ms, completed)
         VALUES (?1, ?2, ?3, ?4)",
        params![
            track_id.0,
            started_at,
            played_ms as i64,
            i64::from(completed)
        ],
    )?;
    if completed {
        conn.execute(
            "UPDATE tracks SET play_count = play_count + 1, last_played_at = ?1 WHERE id = ?2",
            params![started_at, track_id.0],
        )?;
    }
    Ok(())
}
