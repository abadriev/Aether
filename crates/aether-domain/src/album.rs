use serde::{Deserialize, Serialize};

use crate::{AlbumId, ArtistId};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AlbumRow {
    pub id: AlbumId,
    pub title: String,
    pub artist_id: Option<ArtistId>,
    pub artist_name: Option<String>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub artwork_thumb: Option<String>,
}
