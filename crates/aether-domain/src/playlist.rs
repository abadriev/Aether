use serde::{Deserialize, Serialize};

use crate::{PlaylistId, PlaylistItemId, PlaylistKind, TrackRow};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistRow {
    pub id: PlaylistId,
    pub name: String,
    pub kind: PlaylistKind,
    pub track_count: u32,
    pub duration_ms: u64,
    pub artwork_thumb: Option<String>,
    pub updated_at: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PlaylistItemRow {
    pub item_id: PlaylistItemId,
    pub sort_key: String,
    pub added_at: i64,
    pub track: TrackRow,
}
