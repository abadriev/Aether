use aether_domain::{
    AudioCandidate, DownloadJobId, DownloadJobRow, JobFilter, JobState, ResolverId, TrackId,
};
use rusqlite::{Connection, params};

use crate::error::DbResult;

pub fn enqueue(
    conn: &Connection,
    track_id: TrackId,
    candidate: &AudioCandidate,
    priority: i32,
    now_ms: i64,
) -> DbResult<DownloadJobId> {
    let candidate_json = serde_json::to_string(candidate)?;
    conn.execute(
        "INSERT INTO download_jobs (
            track_id, resolver, candidate, state, priority, created_at, updated_at
         ) VALUES (?1, ?2, ?3, 0, ?4, ?5, ?5)",
        params![
            track_id.0,
            candidate.resolver.as_i64(),
            candidate_json,
            i64::from(priority),
            now_ms,
        ],
    )?;
    Ok(DownloadJobId(conn.last_insert_rowid()))
}

pub fn update_state(
    conn: &Connection,
    id: DownloadJobId,
    state: JobState,
    bytes_done: u64,
    bytes_total: Option<u64>,
    last_error: Option<&str>,
    now_ms: i64,
) -> DbResult<()> {
    conn.execute(
        "UPDATE download_jobs
         SET state = ?1, bytes_done = ?2, bytes_total = COALESCE(?3, bytes_total),
             last_error = ?4, updated_at = ?5
         WHERE id = ?6",
        params![
            state.as_i64(),
            bytes_done as i64,
            bytes_total.map(|v| v as i64),
            last_error,
            now_ms,
            id.0,
        ],
    )?;
    Ok(())
}

/// Resets jobs interrupted mid-flight (`Resolving`/`Downloading`/`Verifying`) back to `Queued`.
pub fn recover_interrupted(conn: &Connection, now_ms: i64) -> DbResult<usize> {
    let count = conn.execute(
        "UPDATE download_jobs
         SET state = 0, updated_at = ?1
         WHERE state IN (1, 2, 3)",
        params![now_ms],
    )?;
    Ok(count)
}

pub fn list(conn: &Connection, filter: JobFilter) -> DbResult<Vec<DownloadJobRow>> {
    let where_clause = match filter {
        JobFilter::All => "",
        JobFilter::Active => "WHERE state IN (0, 1, 2, 3, 6)",
        JobFilter::Failed => "WHERE state = 5",
        JobFilter::Done => "WHERE state = 4",
    };
    let sql = format!(
        "SELECT id, track_id, resolver, state, bytes_done, bytes_total, last_error
         FROM download_jobs {where_clause}
         ORDER BY priority DESC, created_at ASC"
    );
    let mut stmt = conn.prepare(&sql)?;
    let rows = stmt.query_map([], |r| {
        Ok(DownloadJobRow {
            id: DownloadJobId(r.get(0)?),
            track_id: TrackId(r.get(1)?),
            resolver: ResolverId::from_i64(r.get(2)?).unwrap_or(ResolverId::CustomHttp),
            state: JobState::from_i64(r.get(3)?).unwrap_or(JobState::Failed),
            bytes_done: r.get::<_, i64>(4)? as u64,
            bytes_total: r.get::<_, Option<i64>>(5)?.map(|v| v as u64),
            last_error: r.get(6)?,
        })
    })?;
    let mut out = Vec::new();
    for r in rows {
        out.push(r?);
    }
    Ok(out)
}
