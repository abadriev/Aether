use serde::{Deserialize, Serialize};

use crate::{
    AuthState, ChangeScope, CoreError, DownloadJobId, ExportTicket, ImportTicket, JobState,
    PlaybackSnapshot, ProviderId, RemoteSearchPage, ResolverId, ScanTicket, SearchTicket,
    SoundState, StemTicket, TrackId,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RootLocation {
    pub path: String,
    pub bookmark: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CoreSnapshot {
    pub library_version: u64,
    pub queue_version: u64,
    pub playback: PlaybackSnapshot,
    pub sound: SoundState,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum PlaybackEvent {
    Snapshot(Box<PlaybackSnapshot>),
    Position { position_ms: u64, timestamp_ms: i64 },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScanProgress {
    pub ticket: ScanTicket,
    pub scanned: u64,
    pub total: Option<u64>,
    pub added: u64,
    pub updated: u64,
    pub failed: u64,
    pub done: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadJobRow {
    pub id: DownloadJobId,
    pub track_id: TrackId,
    pub resolver: ResolverId,
    pub state: JobState,
    pub bytes_done: u64,
    pub bytes_total: Option<u64>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DownloadEvent {
    pub job: DownloadJobRow,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CacheUsage {
    pub total_bytes: u64,
    pub pinned_bytes: u64,
    pub evictable_bytes: u64,
    pub limit_bytes: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportProgress {
    pub ticket: ImportTicket,
    pub imported: u32,
    pub total: Option<u32>,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StemProgress {
    pub ticket: StemTicket,
    pub track_id: TrackId,
    pub progress: f32,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ExportProgress {
    pub ticket: ExportTicket,
    pub track_id: TrackId,
    pub progress: f32,
    pub done: bool,
    pub error: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CoreEvent {
    Snapshot(Box<CoreSnapshot>),
    Playback(PlaybackEvent),
    QueueChanged {
        version: u64,
    },
    LibraryChanged {
        version: u64,
        scope: ChangeScope,
    },
    Scan(ScanProgress),
    Download(DownloadEvent),
    RemoteSearch {
        ticket: SearchTicket,
        provider: ProviderId,
        result: Result<RemoteSearchPage, CoreError>,
    },
    Import(ImportProgress),
    Auth {
        provider: ProviderId,
        state: AuthState,
    },
    Notice(CoreError),
    Sound(Box<SoundState>),
    Levels {
        peak_l_db: f32,
        peak_r_db: f32,
        gain_reduction_db: f32,
    },
    Stems(StemProgress),
    Export(ExportProgress),
}
