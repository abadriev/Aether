use serde::{Deserialize, Serialize};

use crate::{DeviceId, QueueItemId, QueueOriginKind, RepeatMode, TrackRow};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueOrigin {
    pub kind: QueueOriginKind,
    pub id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueItemRow {
    pub id: QueueItemId,
    pub is_priority: bool,
    pub origin: QueueOrigin,
    pub track: TrackRow,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QueueWindow {
    pub version: u64,
    pub total_len: u32,
    pub current_index: Option<u32>,
    pub start: u32,
    pub items: Vec<QueueItemRow>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PlaybackStatus {
    Stopped,
    Loading,
    Playing,
    Paused,
    Buffering,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlaybackSnapshot {
    pub status: PlaybackStatus,
    pub current_item: Option<QueueItemId>,
    pub current_track: Option<TrackRow>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub shuffle: bool,
    pub repeat: RepeatMode,
    pub output_device: Option<DeviceId>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OutputDevice {
    pub id: DeviceId,
    pub name: String,
    pub is_default: bool,
}
