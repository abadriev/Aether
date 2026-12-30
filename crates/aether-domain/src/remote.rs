use serde::{Deserialize, Serialize};

use crate::{
    AudioFormat, EntityKind, OfflineAbility, ProviderId, QualityTier, RemoteKey, ResolverId,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ExternalId {
    pub provider: ProviderId,
    pub id: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTrack {
    pub key: RemoteKey,
    pub provider: ProviderId,
    pub title: String,
    pub artist_display: String,
    pub album_title: Option<String>,
    pub duration_ms: u32,
    pub artwork_url: Option<String>,
    pub playable_offline: OfflineAbility,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteTrackMeta {
    pub external_id: ExternalId,
    pub title: String,
    pub artists: Vec<String>,
    pub album_title: Option<String>,
    pub duration_ms: u32,
    pub isrc: Option<String>,
    pub year: Option<i32>,
    pub artwork_url: Option<String>,
    pub web_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteSearchPage {
    pub tracks: Vec<RemoteTrack>,
    pub next_cursor: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemotePlaylist {
    pub external_id: ExternalId,
    pub name: String,
    pub artwork_url: Option<String>,
    pub tracks: Vec<RemoteTrackMeta>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemoteEntityRef {
    pub provider: ProviderId,
    pub kind: EntityKind,
    pub external_id: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AudioCandidate {
    pub resolver: ResolverId,
    pub locator: String,
    pub format: AudioFormat,
    pub expected_ext: Option<String>,
    pub tier: QualityTier,
    pub bitrate_kbps: Option<u16>,
    pub match_score: f32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum FetchPlan {
    Progressive {
        url: String,
        headers: Vec<(String, String)>,
    },
    Hls {
        segments: Vec<String>,
        headers: Vec<(String, String)>,
    },
    LocalFile {
        path: String,
    },
}
