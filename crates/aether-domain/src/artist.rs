use serde::{Deserialize, Serialize};

use crate::ArtistId;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArtistRow {
    pub id: ArtistId,
    pub name: String,
    pub track_count: u32,
    pub artwork_thumb: Option<String>,
}
