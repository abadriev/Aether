use serde::{Deserialize, Serialize};

macro_rules! i64_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub i64);
    };
}

macro_rules! u64_id {
    ($name:ident) => {
        #[derive(
            Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
        )]
        #[serde(transparent)]
        pub struct $name(pub u64);
    };
}

i64_id!(TrackId);
i64_id!(AlbumId);
i64_id!(ArtistId);
i64_id!(PlaylistId);
i64_id!(PlaylistItemId);
i64_id!(QueueItemId);
i64_id!(DownloadJobId);
i64_id!(ArtworkId);
i64_id!(RootId);
i64_id!(MediaFileId);
i64_id!(CacheEntryId);
i64_id!(PresetId);
i64_id!(StemSetId);

u64_id!(ListHandle);
u64_id!(SessionId);
u64_id!(SearchTicket);
u64_id!(ScanTicket);
u64_id!(ImportTicket);
u64_id!(StemTicket);
u64_id!(ExportTicket);
u64_id!(RemoteKey);

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub String);
