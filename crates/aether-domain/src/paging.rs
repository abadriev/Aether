use serde::{Deserialize, Serialize};

use crate::{AlbumId, AlbumRow, ArtistId, ArtistRow, ListHandle, PlaylistId, TrackRow, TrackSort};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TrackScope {
    Library,
    Offline,
    Album(AlbumId),
    Artist(ArtistId),
    Playlist(PlaylistId),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrackQuery {
    pub scope: TrackScope,
    pub sort: TrackSort,
    pub filter: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ListInfo {
    pub handle: ListHandle,
    pub len: u32,
    pub library_version: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocalSearchResult {
    pub tracks: Vec<TrackRow>,
    pub albums: Vec<AlbumRow>,
    pub artists: Vec<ArtistRow>,
}
