use aether_domain::{DeviceId, QueueItemId, RepeatMode};
use rusqlite::{Connection, params};

use crate::error::DbResult;

#[derive(Debug, Clone, PartialEq)]
pub struct StoredPlaybackState {
    pub current_item_id: Option<QueueItemId>,
    pub position_ms: u64,
    pub shuffle: bool,
    pub repeat_mode: RepeatMode,
    pub volume: f32,
    pub output_device: Option<DeviceId>,
    pub queue_version: u64,
    pub updated_at: i64,
}

pub fn load(conn: &Connection) -> DbResult<StoredPlaybackState> {
    Ok(conn.query_row(
        "SELECT current_item_id, position_ms, shuffle, repeat_mode, volume, output_device, queue_version, updated_at
         FROM playback_state WHERE id = 1",
        [],
        |r| {
            Ok(StoredPlaybackState {
                current_item_id: r.get::<_, Option<i64>>(0)?.map(QueueItemId),
                position_ms: r.get::<_, i64>(1)? as u64,
                shuffle: r.get::<_, i64>(2)? != 0,
                repeat_mode: RepeatMode::from_i64(r.get(3)?).unwrap_or(RepeatMode::Off),
                volume: (r.get::<_, f64>(4)? as f32).clamp(0.0, 1.0),
                output_device: r.get::<_, Option<String>>(5)?.map(DeviceId),
                queue_version: r.get::<_, i64>(6)? as u64,
                updated_at: r.get(7)?,
            })
        },
    )?)
}

pub fn save(conn: &Connection, st: &StoredPlaybackState) -> DbResult<()> {
    conn.execute(
        "UPDATE playback_state
         SET current_item_id = ?1,
             position_ms = ?2,
             shuffle = ?3,
             repeat_mode = ?4,
             volume = ?5,
             output_device = ?6,
             queue_version = ?7,
             updated_at = ?8
         WHERE id = 1",
        params![
            st.current_item_id.map(|id| id.0),
            st.position_ms as i64,
            i64::from(st.shuffle),
            st.repeat_mode.as_i64(),
            f64::from(st.volume.clamp(0.0, 1.0)),
            st.output_device.as_ref().map(|d| d.0.as_str()),
            st.queue_version as i64,
            st.updated_at,
        ],
    )?;
    Ok(())
}
