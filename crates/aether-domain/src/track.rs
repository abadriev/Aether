use serde::{Deserialize, Serialize};

use crate::{
    AlbumId, Availability, FormatBadge, MediaFileId, MediaFileKind, Origin, RootId, TrackId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackRow {
    pub id: TrackId,
    pub title: String,
    pub artist_display: String,
    pub album_title: Option<String>,
    pub duration_ms: u32,
    pub origin: Origin,
    pub availability: Availability,
    pub format_badge: Option<FormatBadge>,
    pub artwork_thumb: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MediaFileInfo {
    pub id: MediaFileId,
    pub track_id: TrackId,
    pub kind: MediaFileKind,
    pub root_id: Option<RootId>,
    pub path: String,
    pub size_bytes: u64,
    pub file_ext: String,
    pub codec: String,
    pub container: Option<String>,
    pub is_lossless: bool,
    pub quality_rank: i32,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u16>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrackDetails {
    pub row: TrackRow,
    pub album_id: Option<AlbumId>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub isrc: Option<String>,
    pub replaygain_track_db: Option<f32>,
    pub replaygain_album_db: Option<f32>,
    pub play_count: u32,
    pub last_played_at: Option<i64>,
    pub rating: Option<u8>,
    pub added_at: i64,
    pub artwork_large: Option<String>,
    pub media_files: Vec<MediaFileInfo>,
}
