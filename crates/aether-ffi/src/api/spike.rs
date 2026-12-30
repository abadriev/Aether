use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Instant;

use aether_db::Db;
use aether_db::repo::media_files::{self, NewMediaFile};
use aether_db::repo::roots;
use aether_db::repo::tracks::{self, NewTrack};
use aether_domain::{
    Availability, MediaFileKind, Origin, RootLocation, TrackId, TrackQuery, TrackRow, TrackScope,
    TrackSort,
};
use flutter_rust_bridge::frb;
use parking_lot::RwLock;

static DB_STATE: RwLock<Option<Db>> = RwLock::new(None);
static LIST_REGISTRY: RwLock<Option<HashMap<u64, Vec<TrackId>>>> = RwLock::new(None);
static NEXT_HANDLE: AtomicU64 = AtomicU64::new(1);

#[frb]
pub struct SpikeListInfo {
    pub handle: u64,
    pub len: u32,
    pub sqlite_version: String,
    pub open_ms: f64,
}

#[frb]
pub struct SpikeTrackRow {
    pub id: i64,
    pub title: String,
    pub artist_display: String,
    pub album_title: Option<String>,
    pub duration_ms: u32,
    pub format_label: Option<String>,
    pub is_lossless: bool,
}

impl From<TrackRow> for SpikeTrackRow {
    fn from(r: TrackRow) -> Self {
        let (format_label, is_lossless) = match r.format_badge {
            Some(b) => {
                let label = match (b.is_lossless, b.bit_depth, b.sample_rate_hz, b.bitrate_kbps) {
                    (true, Some(bits), Some(sr), _) => {
                        format!("{} {}/{}", b.format.display_label(), bits, sr / 1000)
                    }
                    (false, _, _, Some(br)) => format!("{} {}", b.format.display_label(), br),
                    _ => b.format.display_label().to_string(),
                };
                (Some(label), b.is_lossless)
            }
            None => (None, false),
        };
        Self {
            id: r.id.0,
            title: r.title,
            artist_display: r.artist_display,
            album_title: r.album_title,
            duration_ms: r.duration_ms,
            format_label,
            is_lossless,
        }
    }
}

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

/// Opens (and if empty, seeds `seed_count` tracks into) the SQLite DB, then opens a `ListHandle`.
pub fn open_spike_list(db_path: String, seed_count: u32) -> Result<SpikeListInfo, String> {
    let t0 = Instant::now();
    let db = Db::open(PathBuf::from(&db_path)).map_err(|e| e.to_string())?;
    let sqlite_version = db.sqlite_version().to_string();

    let existing = db
        .readers()
        .read(tracks::count_library)
        .map_err(|e| e.to_string())?;

    if existing == 0 && seed_count > 0 {
        seed_synthetic(&db, seed_count as usize).map_err(|e| e.to_string())?;
    }

    let ids = db
        .readers()
        .read(|conn| {
            tracks::open_list_ids(
                conn,
                &TrackQuery {
                    scope: TrackScope::Library,
                    sort: TrackSort::AddedDesc,
                    filter: None,
                },
            )
        })
        .map_err(|e| e.to_string())?;

    let len = ids.len() as u32;
    let handle = NEXT_HANDLE.fetch_add(1, Ordering::Relaxed);

    *DB_STATE.write() = Some(db);
    LIST_REGISTRY
        .write()
        .get_or_insert_with(HashMap::new)
        .insert(handle, ids);

    Ok(SpikeListInfo {
        handle,
        len,
        sqlite_version,
        open_ms: t0.elapsed().as_secs_f64() * 1000.0,
    })
}

/// Fetches a bounded window (`count <= 256`) of `TrackRow`s for a `ListHandle`.
pub fn fetch_spike_rows(handle: u64, start: u32, count: u16) -> Result<Vec<SpikeTrackRow>, String> {
    let slice: Vec<TrackId> = {
        let guard = LIST_REGISTRY.read();
        let Some(map) = guard.as_ref() else {
            return Err("list registry not initialized".to_string());
        };
        let Some(ids) = map.get(&handle) else {
            return Err(format!("unknown list handle {handle}"));
        };
        let s = (start as usize).min(ids.len());
        let e = s.saturating_add(usize::from(count.min(256))).min(ids.len());
        ids[s..e].to_vec()
    };

    if slice.is_empty() {
        return Ok(Vec::new());
    }

    let db_guard = DB_STATE.read();
    let Some(db) = db_guard.as_ref() else {
        return Err("database not opened".to_string());
    };
    let rows = db
        .readers()
        .read(|conn| tracks::fetch_rows_by_ids(conn, &slice))
        .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(SpikeTrackRow::from).collect())
}

/// Runs interruptible FTS5 prefix search against the live SQLite DB.
pub fn search_spike_tracks(query: String, limit: u16) -> Result<Vec<SpikeTrackRow>, String> {
    let db_guard = DB_STATE.read();
    let Some(db) = db_guard.as_ref() else {
        return Err("database not opened".to_string());
    };
    let rows = db
        .readers()
        .read_interruptible_search(|conn| {
            let ids = tracks::search_track_ids_fts(conn, &query, limit.min(200))?;
            tracks::fetch_rows_by_ids(conn, &ids)
        })
        .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(SpikeTrackRow::from).collect())
}

pub fn close_spike_list(handle: u64) {
    if let Some(map) = LIST_REGISTRY.write().as_mut() {
        map.remove(&handle);
    }
}

pub fn shutdown_spike() {
    *LIST_REGISTRY.write() = None;
    if let Some(db) = DB_STATE.write().take() {
        let _ = db.shutdown();
    }
}

fn seed_synthetic(db: &Db, count: usize) -> aether_db::DbResult<()> {
    let root_id = db.writer().exec(|tx| {
        roots::add(
            tx,
            &RootLocation {
                path: "C:/Music/Spike".to_string(),
                bookmark: None,
            },
        )
    })?;

    let artists = [
        "Linkin Park",
        "Daft Punk",
        "Radiohead",
        "Кино",
        "Ёлка",
        "Aphex Twin",
        "Burial",
        "Massive Attack",
        "M83",
        "Nujabes",
    ];
    let albums = [
        "Meteora",
        "Discovery",
        "OK Computer",
        "Группа крови",
        "Точки расставлены",
        "Selected Ambient Works",
        "Untrue",
        "Mezzanine",
        "Hurry Up, We're Dreaming",
        "Modal Soul",
    ];
    let words = [
        "Midnight",
        "Shadow",
        "Electric",
        "Echo",
        "Dream",
        "Pulse",
        "Velvet",
        "Horizon",
        "Звезда",
        "Север",
    ];

    let batch_size = 5000usize;
    let mut done = 0usize;
    while done < count {
        let take = batch_size.min(count - done);
        let start_idx = done;
        let mut batch = Vec::with_capacity(take);
        for offset in 0..take {
            let idx = start_idx + offset;
            batch.push(NewTrack {
                title: format!(
                    "{} {} #{idx}",
                    words[idx % words.len()],
                    words[(idx / 7) % words.len()]
                ),
                artist_display: artists[idx % artists.len()].to_string(),
                album_id: None,
                album_title_for_fts: Some(albums[(idx / 3) % albums.len()].to_string()),
                track_no: Some((idx % 14) as u32 + 1),
                disc_no: Some(1),
                year: Some(1995 + (idx % 30) as i32),
                genre: None,
                duration_ms: 175_000 + (idx % 140) as u32 * 1000,
                isrc: None,
                origin: Origin::Local,
                availability: Availability::Offline,
                in_library: true,
                artwork_id: None,
                replaygain_track_db: None,
                replaygain_album_db: None,
                now_ms: 1_700_000_000_000 + idx as i64,
            });
        }
        db.writer().exec(move |tx| {
            let ids = tracks::insert_batch(tx, &batch)?;
            for (offset, tid) in ids.into_iter().enumerate() {
                let idx = start_idx + offset;
                let is_flac = idx % 2 == 0;
                media_files::insert(
                    tx,
                    &NewMediaFile {
                        track_id: tid,
                        kind: MediaFileKind::Local,
                        root_id: Some(root_id),
                        path: if is_flac {
                            format!("track_{idx}.flac")
                        } else {
                            format!("track_{idx}.mp3")
                        },
                        size_bytes: if is_flac { 32_000_000 } else { 8_000_000 },
                        mtime_ns: 1_700_000_000_000_000_000,
                        partial_hash: None,
                        file_ext: if is_flac { "flac" } else { "mp3" }.to_string(),
                        codec: if is_flac { "flac" } else { "mp3" }.to_string(),
                        container: Some(if is_flac { "flac" } else { "mp3" }.to_string()),
                        sample_rate: Some(if is_flac { 96_000 } else { 44_100 }),
                        channels: Some(2),
                        bit_depth: if is_flac { Some(24) } else { None },
                        bitrate_kbps: if is_flac { None } else { Some(320) },
                        scanned_at: 1_700_000_000_000,
                    },
                )?;
            }
            Ok(())
        })?;
        done += take;
    }
    Ok(())
}
