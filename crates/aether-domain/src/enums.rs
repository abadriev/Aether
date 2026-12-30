use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProviderId {
    Deezer = 1,
    Itunes = 2,
    MusicBrainz = 3,
    SoundCloud = 4,
    Audius = 5,
    Piped = 6,
    OpenSubsonic = 7,
    Spotify = 8,
    Custom = 9,
}

impl ProviderId {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            1 => Some(Self::Deezer),
            2 => Some(Self::Itunes),
            3 => Some(Self::MusicBrainz),
            4 => Some(Self::SoundCloud),
            5 => Some(Self::Audius),
            6 => Some(Self::Piped),
            7 => Some(Self::OpenSubsonic),
            8 => Some(Self::Spotify),
            9 => Some(Self::Custom),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Origin {
    Local = 0,
    Deezer = 1,
    Itunes = 2,
    MusicBrainz = 3,
    SoundCloud = 4,
    Audius = 5,
    Piped = 6,
    OpenSubsonic = 7,
    Spotify = 8,
    Custom = 9,
}

impl Origin {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Local),
            1 => Some(Self::Deezer),
            2 => Some(Self::Itunes),
            3 => Some(Self::MusicBrainz),
            4 => Some(Self::SoundCloud),
            5 => Some(Self::Audius),
            6 => Some(Self::Piped),
            7 => Some(Self::OpenSubsonic),
            8 => Some(Self::Spotify),
            9 => Some(Self::Custom),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ResolverId {
    LocalMatch = 0,
    OpenSubsonic = 1,
    Audius = 2,
    Piped = 3,
    SoundCloudWeb = 4,
    Cobalt = 5,
    YtDlpSidecar = 6,
    CustomHttp = 7,
}

impl ResolverId {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::LocalMatch),
            1 => Some(Self::OpenSubsonic),
            2 => Some(Self::Audius),
            3 => Some(Self::Piped),
            4 => Some(Self::SoundCloudWeb),
            5 => Some(Self::Cobalt),
            6 => Some(Self::YtDlpSidecar),
            7 => Some(Self::CustomHttp),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Availability {
    Offline = 0,
    RemoteOnly = 1,
    Downloading = 2,
    Missing = 3,
    Unavailable = 4,
}

impl Availability {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Offline),
            1 => Some(Self::RemoteOnly),
            2 => Some(Self::Downloading),
            3 => Some(Self::Missing),
            4 => Some(Self::Unavailable),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ArtistRole {
    Main = 0,
    Featured = 1,
    Composer = 2,
    Remixer = 3,
}

impl ArtistRole {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Main),
            1 => Some(Self::Featured),
            2 => Some(Self::Composer),
            3 => Some(Self::Remixer),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum MediaFileKind {
    Local = 0,
    Cached = 1,
}

impl MediaFileKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Local),
            1 => Some(Self::Cached),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EntityKind {
    Track = 0,
    Album = 1,
    Artist = 2,
    Playlist = 3,
}

impl EntityKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Track),
            1 => Some(Self::Album),
            2 => Some(Self::Artist),
            3 => Some(Self::Playlist),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PlaylistKind {
    Manual = 0,
    Imported = 1,
    Smart = 2,
}

impl PlaylistKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Manual),
            1 => Some(Self::Imported),
            2 => Some(Self::Smart),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum QueueOriginKind {
    Manual = 0,
    Album = 1,
    Playlist = 2,
    Artist = 3,
    Search = 4,
    Library = 5,
}

impl QueueOriginKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Manual),
            1 => Some(Self::Album),
            2 => Some(Self::Playlist),
            3 => Some(Self::Artist),
            4 => Some(Self::Search),
            5 => Some(Self::Library),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum RepeatMode {
    #[default]
    Off = 0,
    All = 1,
    One = 2,
}

impl RepeatMode {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Off),
            1 => Some(Self::All),
            2 => Some(Self::One),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JobState {
    Queued = 0,
    Resolving = 1,
    Downloading = 2,
    Verifying = 3,
    Done = 4,
    Failed = 5,
    Paused = 6,
    Cancelled = 7,
}

impl JobState {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Queued),
            1 => Some(Self::Resolving),
            2 => Some(Self::Downloading),
            3 => Some(Self::Verifying),
            4 => Some(Self::Done),
            5 => Some(Self::Failed),
            6 => Some(Self::Paused),
            7 => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CacheEntryKind {
    Audio = 0,
    Artwork = 1,
    Stem = 2,
}

impl CacheEntryKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Audio),
            1 => Some(Self::Artwork),
            2 => Some(Self::Stem),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StemKind {
    Vocals = 0,
    Drums = 1,
    Bass = 2,
    Other = 3,
}

impl StemKind {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Vocals),
            1 => Some(Self::Drums),
            2 => Some(Self::Bass),
            3 => Some(Self::Other),
            _ => None,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum StemState {
    Queued = 0,
    Running = 1,
    Done = 2,
    Failed = 3,
    Cancelled = 4,
}

impl StemState {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Queued),
            1 => Some(Self::Running),
            2 => Some(Self::Done),
            3 => Some(Self::Failed),
            4 => Some(Self::Cancelled),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TrackSort {
    #[default]
    AddedDesc,
    Title,
    Artist,
    Album,
    Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AlbumSort {
    #[default]
    Title,
    YearDesc,
    AddedDesc,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ScanMode {
    Incremental,
    Full,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum EnqueuePos {
    Next,
    End,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum JobOp {
    Pause,
    Resume,
    Cancel,
    Retry,
    Prioritize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum JobFilter {
    #[default]
    All,
    Active,
    Failed,
    Done,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum OfflineAbility {
    Resolvable,
    NeedsMatch,
    NotAvailable,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum AuthState {
    SignedOut,
    SigningIn,
    SignedIn { display_name: Option<String> },
    Error(String),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ChangeScope {
    All,
    Tracks,
    Playlists,
    Albums,
    Artists,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NetworkState {
    Offline,
    Metered,
    Unmetered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum PowerState {
    Normal,
    LowPower,
}
