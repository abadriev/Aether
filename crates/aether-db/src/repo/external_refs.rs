use aether_domain::{EntityKind, ProviderId};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::DbResult;

pub fn upsert(
    conn: &Connection,
    provider: ProviderId,
    entity_kind: EntityKind,
    external_id: &str,
    entity_id: i64,
    url: Option<&str>,
    payload: Option<&str>,
    fetched_at: i64,
) -> DbResult<()> {
    conn.execute(
        "INSERT INTO external_refs (provider, entity_kind, external_id, entity_id, url, payload, fetched_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(provider, entity_kind, external_id) DO UPDATE SET
           entity_id = excluded.entity_id,
           url = excluded.url,
           payload = excluded.payload,
           fetched_at = excluded.fetched_at",
        params![
            provider.as_i64(),
            entity_kind.as_i64(),
            external_id,
            entity_id,
            url,
            payload,
            fetched_at,
        ],
    )?;
    Ok(())
}

pub fn find_entity(
    conn: &Connection,
    provider: ProviderId,
    entity_kind: EntityKind,
    external_id: &str,
) -> DbResult<Option<i64>> {
    Ok(conn
        .query_row(
            "SELECT entity_id FROM external_refs
             WHERE provider = ?1 AND entity_kind = ?2 AND external_id = ?3",
            params![provider.as_i64(), entity_kind.as_i64(), external_id],
            |r| r.get(0),
        )
        .optional()?)
}
