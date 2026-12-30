use aether_domain::{
    CacheEntryId, FxParams, LoopRegion, MediaFileId, PresetId, PresetRow, SpeedMode, StemKind,
    StemMix, StemSetId, StemState, TrackId,
};
use rusqlite::{Connection, OptionalExtension, params};

use crate::error::DbResult;

#[derive(Debug, Clone, PartialEq)]
pub struct TrackSoundRecord {
    pub track_id: TrackId,
    pub speed: f32,
    pub pitch_cents: i16,
    pub speed_mode: SpeedMode,
    pub gain_db: f32,
    pub loop_region: Option<LoopRegion>,
    pub loop_enabled: bool,
    pub fx_override: Option<FxParams>,
    pub stem_mix: Option<StemMix>,
    pub updated_at: i64,
}

pub fn save_preset(
    conn: &Connection,
    name: &str,
    builtin: bool,
    params_fx: &FxParams,
    now_ms: i64,
) -> DbResult<PresetId> {
    let json = serde_json::to_string(params_fx)?;
    conn.execute(
        "INSERT INTO sound_presets (name, builtin, params, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?4)
         ON CONFLICT(name) DO UPDATE SET params = excluded.params, updated_at = excluded.updated_at",
        params![name, i64::from(builtin), json, now_ms],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM sound_presets WHERE name = ?1",
        params![name],
        |r| r.get(0),
    )?;
    Ok(PresetId(id))
}

pub fn list_presets(conn: &Connection) -> DbResult<Vec<PresetRow>> {
    let mut stmt = conn.prepare_cached(
        "SELECT id, name, builtin, params FROM sound_presets ORDER BY builtin DESC, name ASC",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            PresetId(r.get(0)?),
            r.get::<_, String>(1)?,
            r.get::<_, i64>(2)? != 0,
            r.get::<_, String>(3)?,
        ))
    })?;
    let mut out = Vec::new();
    for r in rows {
        let (id, name, builtin, json) = r?;
        let params: FxParams = serde_json::from_str(&json)?;
        out.push(PresetRow {
            id,
            name,
            builtin,
            params,
        });
    }
    Ok(out)
}

pub fn delete_preset(conn: &Connection, id: PresetId) -> DbResult<bool> {
    let changed = conn.execute(
        "DELETE FROM sound_presets WHERE id = ?1 AND builtin = 0",
        params![id.0],
    )?;
    Ok(changed > 0)
}

pub fn get_preset(conn: &Connection, id: PresetId) -> DbResult<Option<PresetRow>> {
    let row = conn
        .query_row(
            "SELECT id, name, builtin, params FROM sound_presets WHERE id = ?1",
            params![id.0],
            |r| {
                Ok((
                    PresetId(r.get(0)?),
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)? != 0,
                    r.get::<_, String>(3)?,
                ))
            },
        )
        .optional()?;
    match row {
        Some((id, name, builtin, json)) => {
            let params: FxParams = serde_json::from_str(&json)?;
            Ok(Some(PresetRow {
                id,
                name,
                builtin,
                params,
            }))
        }
        None => Ok(None),
    }
}

pub fn delete_track_sound(conn: &Connection, track_id: TrackId) -> DbResult<()> {
    conn.execute(
        "DELETE FROM track_sound WHERE track_id = ?1",
        params![track_id.0],
    )?;
    Ok(())
}

pub fn upsert_track_sound(conn: &Connection, rec: &TrackSoundRecord) -> DbResult<()> {
    let fx_json = rec
        .fx_override
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let stem_json = rec
        .stem_mix
        .as_ref()
        .map(serde_json::to_string)
        .transpose()?;
    let (a_ms, b_ms) = match rec.loop_region {
        Some(lr) => (Some(lr.a_ms as i64), Some(lr.b_ms as i64)),
        None => (None, None),
    };
    conn.execute(
        "INSERT INTO track_sound (
            track_id, speed, pitch_cents, speed_mode, gain_db,
            loop_a_ms, loop_b_ms, loop_enabled, fx_override, stem_mix, updated_at
         ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
         ON CONFLICT(track_id) DO UPDATE SET
           speed = excluded.speed,
           pitch_cents = excluded.pitch_cents,
           speed_mode = excluded.speed_mode,
           gain_db = excluded.gain_db,
           loop_a_ms = excluded.loop_a_ms,
           loop_b_ms = excluded.loop_b_ms,
           loop_enabled = excluded.loop_enabled,
           fx_override = excluded.fx_override,
           stem_mix = excluded.stem_mix,
           updated_at = excluded.updated_at",
        params![
            rec.track_id.0,
            f64::from(rec.speed.clamp(0.5, 2.0)),
            i64::from(rec.pitch_cents.clamp(-1200, 1200)),
            rec.speed_mode.as_i64(),
            f64::from(rec.gain_db.clamp(-24.0, 12.0)),
            a_ms,
            b_ms,
            i64::from(rec.loop_enabled),
            fx_json,
            stem_json,
            rec.updated_at,
        ],
    )?;
    Ok(())
}

pub fn get_track_sound(conn: &Connection, track_id: TrackId) -> DbResult<Option<TrackSoundRecord>> {
    let row = conn
        .query_row(
            "SELECT speed, pitch_cents, speed_mode, gain_db, loop_a_ms, loop_b_ms,
                    loop_enabled, fx_override, stem_mix, updated_at
             FROM track_sound WHERE track_id = ?1",
            params![track_id.0],
            |r| {
                Ok((
                    r.get::<_, f64>(0)? as f32,
                    r.get::<_, i64>(1)? as i16,
                    SpeedMode::from_i64(r.get(2)?).unwrap_or(SpeedMode::Independent),
                    r.get::<_, f64>(3)? as f32,
                    r.get::<_, Option<i64>>(4)?,
                    r.get::<_, Option<i64>>(5)?,
                    r.get::<_, i64>(6)? != 0,
                    r.get::<_, Option<String>>(7)?,
                    r.get::<_, Option<String>>(8)?,
                    r.get::<_, i64>(9)?,
                ))
            },
        )
        .optional()?;

    let Some((speed, pitch_cents, speed_mode, gain_db, a, b, loop_enabled, fx_s, st_s, updated_at)) =
        row
    else {
        return Ok(None);
    };

    let loop_region = match (a, b) {
        (Some(a_ms), Some(b_ms)) if b_ms > a_ms => Some(LoopRegion {
            a_ms: a_ms as u64,
            b_ms: b_ms as u64,
        }),
        _ => None,
    };
    let fx_override = fx_s.as_deref().map(serde_json::from_str).transpose()?;
    let stem_mix = st_s.as_deref().map(serde_json::from_str).transpose()?;

    Ok(Some(TrackSoundRecord {
        track_id,
        speed,
        pitch_cents,
        speed_mode,
        gain_db,
        loop_region,
        loop_enabled,
        fx_override,
        stem_mix,
        updated_at,
    }))
}

pub fn upsert_stem_set(
    conn: &Connection,
    media_file_id: MediaFileId,
    model: &str,
    state: StemState,
    progress: f32,
    now_ms: i64,
) -> DbResult<StemSetId> {
    conn.execute(
        "INSERT INTO stem_sets (media_file_id, model, state, progress, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)
         ON CONFLICT(media_file_id, model) DO UPDATE SET
           state = excluded.state,
           progress = excluded.progress,
           updated_at = excluded.updated_at",
        params![
            media_file_id.0,
            model,
            state.as_i64(),
            f64::from(progress),
            now_ms,
        ],
    )?;
    let id: i64 = conn.query_row(
        "SELECT id FROM stem_sets WHERE media_file_id = ?1 AND model = ?2",
        params![media_file_id.0, model],
        |r| r.get(0),
    )?;
    Ok(StemSetId(id))
}

pub fn attach_stem_file(
    conn: &Connection,
    stem_set_id: StemSetId,
    stem: StemKind,
    cache_entry_id: CacheEntryId,
) -> DbResult<()> {
    conn.execute(
        "INSERT OR REPLACE INTO stem_files (stem_set_id, stem, cache_entry_id)
         VALUES (?1, ?2, ?3)",
        params![stem_set_id.0, stem.as_i64(), cache_entry_id.0],
    )?;
    Ok(())
}
