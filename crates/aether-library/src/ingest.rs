use aether_db::repo::albums;
use aether_db::repo::artists;
use aether_db::repo::media_files::{self, NewMediaFile};
use aether_db::repo::tracks::{self, NewTrack};
use aether_db::{Db, Transaction};
use aether_domain::{
    ArtistRole, ArtworkId, Availability, MediaFileId, MediaFileKind, Origin, RootId, TrackId,
};

use crate::probe::ScannedFile;
use crate::walk::WalkedFile;

pub struct ReadyFile {
    pub scanned: ScannedFile,
    pub artwork_id: Option<ArtworkId>,
    /// Present when updating an existing modified `media_files` row in place.
    pub existing_media: Option<(MediaFileId, TrackId)>,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct IngestCounts {
    pub added: u64,
    pub updated: u64,
}

/// Persists a batch of probed files in a single SQLite write transaction.
/// Duplicate songs (e.g. `.mp3` + `.flac` with same ISRC or title/artist/album/duration)
/// are attached to the same `tracks` row so `ix_media_files_track_best` picks FLAC automatically.
pub fn ingest_batch(
    db: &Db,
    root_id: RootId,
    batch: Vec<ReadyFile>,
    now_ms: i64,
) -> Result<IngestCounts, String> {
    if batch.is_empty() {
        return Ok(IngestCounts::default());
    }
    db.writer()
        .exec(move |tx| {
            let mut counts = IngestCounts::default();
            for item in batch {
                if let Some((mf_id, track_id)) = item.existing_media {
                    update_existing_file(
                        tx,
                        root_id,
                        mf_id,
                        track_id,
                        &item.scanned,
                        item.artwork_id,
                        now_ms,
                    )?;
                    counts.updated += 1;
                } else {
                    insert_new_file(tx, root_id, &item.scanned, item.artwork_id, now_ms)?;
                    counts.added += 1;
                }
            }
            Ok(counts)
        })
        .map_err(|e| e.to_string())
}

pub fn apply_moves_and_removals(
    db: &Db,
    moved: Vec<(MediaFileId, WalkedFile)>,
    removed: Vec<(MediaFileId, TrackId)>,
    now_ms: i64,
) -> Result<(u64, u64), String> {
    if moved.is_empty() && removed.is_empty() {
        return Ok((0, 0));
    }
    db.writer()
        .exec(move |tx| {
            let mut moved_n = 0u64;
            for (mf_id, walked) in moved {
                media_files::update_moved(tx, mf_id, &walked.rel_path, walked.mtime_ns, now_ms)?;
                moved_n += 1;
            }
            let mut removed_n = 0u64;
            for (mf_id, track_id) in removed {
                if media_files::delete(tx, mf_id)? {
                    removed_n += 1;
                    if media_files::count_for_track(tx, track_id)? == 0 {
                        tracks::update_availability(tx, track_id, Availability::Missing, now_ms)?;
                    }
                }
            }
            Ok((moved_n, removed_n))
        })
        .map_err(|e| e.to_string())
}

fn insert_new_file(
    tx: &Transaction<'_>,
    root_id: RootId,
    s: &ScannedFile,
    artwork_id: Option<ArtworkId>,
    now_ms: i64,
) -> aether_db::DbResult<()> {
    let album_artist_id = match s.album_artist.as_deref() {
        Some(name) => Some(artists::upsert(tx, name, None, None, now_ms)?),
        None => None,
    };

    let album_id = match s.album.as_deref() {
        Some(title) => Some(albums::upsert(
            tx,
            title,
            album_artist_id,
            s.year,
            artwork_id,
            now_ms,
        )?),
        None => None,
    };

    let existing_track = tracks::find_duplicate_match(
        tx,
        s.isrc.as_deref(),
        &s.title,
        &s.artist_display,
        album_id,
        s.duration_ms,
    )?;

    let track_id = if let Some(tid) = existing_track {
        tracks::enrich_on_attach(
            tx,
            tid,
            artwork_id,
            s.year,
            s.genre.as_deref(),
            s.isrc.as_deref(),
            now_ms,
        )?;
        tid
    } else {
        let tid = tracks::insert(
            tx,
            &NewTrack {
                title: s.title.clone(),
                artist_display: s.artist_display.clone(),
                album_id,
                album_title_for_fts: s.album.clone(),
                track_no: s.track_no,
                disc_no: s.disc_no,
                year: s.year,
                genre: s.genre.clone(),
                duration_ms: s.duration_ms,
                isrc: s.isrc.clone(),
                origin: Origin::Local,
                availability: Availability::Offline,
                in_library: true,
                artwork_id,
                replaygain_track_db: s.replaygain_track_db,
                replaygain_album_db: s.replaygain_album_db,
                now_ms,
            },
        )?;
        for (idx, artist_name) in s.artists.iter().enumerate() {
            let aid = artists::upsert(tx, artist_name, None, None, now_ms)?;
            let role = if idx == 0 {
                ArtistRole::Main
            } else {
                ArtistRole::Featured
            };
            artists::link_track(tx, tid, aid, role, idx as u32)?;
        }
        tid
    };

    media_files::insert(tx, &to_new_media_file(track_id, root_id, s, now_ms))?;
    Ok(())
}

fn update_existing_file(
    tx: &Transaction<'_>,
    root_id: RootId,
    mf_id: MediaFileId,
    track_id: TrackId,
    s: &ScannedFile,
    artwork_id: Option<ArtworkId>,
    now_ms: i64,
) -> aether_db::DbResult<()> {
    media_files::update_probed(tx, mf_id, &to_new_media_file(track_id, root_id, s, now_ms))?;
    tracks::enrich_on_attach(
        tx,
        track_id,
        artwork_id,
        s.year,
        s.genre.as_deref(),
        s.isrc.as_deref(),
        now_ms,
    )?;
    Ok(())
}

fn to_new_media_file(
    track_id: TrackId,
    root_id: RootId,
    s: &ScannedFile,
    now_ms: i64,
) -> NewMediaFile {
    NewMediaFile {
        track_id,
        kind: MediaFileKind::Local,
        root_id: Some(root_id),
        path: s.rel_path.clone(),
        size_bytes: s.size_bytes,
        mtime_ns: s.mtime_ns,
        partial_hash: Some(s.partial_hash.clone()),
        file_ext: s.file_ext.clone(),
        codec: s.codec.clone(),
        container: s.container.clone(),
        sample_rate: s.sample_rate,
        channels: s.channels,
        bit_depth: s.bit_depth,
        bitrate_kbps: s.bitrate_kbps,
        scanned_at: now_ms,
    }
}
