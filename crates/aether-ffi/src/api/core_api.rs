use std::path::PathBuf;
use std::sync::Arc;
use std::time::Instant;

use aether_core::{AetherCore, CoreConfig, DesktopHost, PlatformHost, default_eq_bands};
use aether_domain::{
    AlbumId, AlbumRow, AlbumSort, ArtistId, ArtistRow, Availability, ChangeScope, CompressorParams,
    CoreEvent, DelayParams, DeviceId, DspParams, EnqueuePos, EqBand, EqParams, FilterKind,
    FxParams, FxSource, LimiterMode, ListHandle, LocalSearchResult, LoopRegion, OutputDevice,
    PlaybackEvent, PlaybackSnapshot, PlaybackStatus, PlaylistId, PlaylistItemId, PlaylistItemRow,
    PlaylistRow, PresetId, PresetRow, QueueItemId, QueueItemRow, QueueOrigin, QueueOriginKind,
    QueueWindow, RepeatMode, ReverbParams, RootId, RootLocation, ScanMode, ScanProgress,
    ScanTicket, SoundScope, SoundState, SpeedMode, StereoParams, TrackDetails, TrackId, TrackQuery,
    TrackRow, TrackScope, TrackSort,
};
use flutter_rust_bridge::frb;
use parking_lot::RwLock;

use crate::frb_generated::StreamSink;

static CORE: RwLock<Option<AetherCore>> = RwLock::new(None);

fn with_core<T>(f: impl FnOnce(&AetherCore) -> T) -> Result<T, String> {
    let g = CORE.read();
    let Some(core) = g.as_ref() else {
        return Err("AetherCore is not started".to_string());
    };
    Ok(f(core))
}

#[frb(init)]
pub fn init_app() {
    flutter_rust_bridge::setup_default_user_utils();
}

// ============================================================================
// FFI DTOs (flat, zero-overhead mirrors for flutter_rust_bridge)
// ============================================================================

#[frb]
#[derive(Clone)]
pub struct FfiCoreStartInfo {
    pub cache_dir: String,
    pub open_ms: f64,
    pub snapshot: FfiCoreSnapshot,
}

#[frb]
#[derive(Clone)]
pub struct FfiCoreSnapshot {
    pub library_version: u64,
    pub queue_version: u64,
    pub playback: FfiPlaybackSnapshot,
    pub sound: FfiSoundState,
}

#[frb]
#[derive(Clone)]
pub struct FfiLibraryRoot {
    pub id: i64,
    pub path: String,
    pub last_scan_at: Option<i64>,
}

#[frb]
#[derive(Clone)]
pub struct FfiListInfo {
    pub handle: u64,
    pub len: u32,
    pub library_version: u64,
}

#[frb]
#[derive(Clone)]
pub struct FfiTrackRow {
    pub id: i64,
    pub title: String,
    pub artist_display: String,
    pub album_title: Option<String>,
    pub duration_ms: u32,
    pub availability: u8,
    pub format_label: Option<String>,
    pub is_lossless: bool,
    pub artwork_thumb: Option<String>,
}

#[frb]
#[derive(Clone)]
pub struct FfiMediaFileInfo {
    pub id: i64,
    pub path: String,
    pub size_bytes: u64,
    pub file_ext: String,
    pub codec: String,
    pub is_lossless: bool,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u16>,
}

#[frb]
#[derive(Clone)]
pub struct FfiTrackDetails {
    pub row: FfiTrackRow,
    pub album_id: Option<i64>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub play_count: u32,
    pub artwork_large: Option<String>,
    pub media_files: Vec<FfiMediaFileInfo>,
}

#[frb]
#[derive(Clone)]
pub struct FfiAlbumRow {
    pub id: i64,
    pub title: String,
    pub artist_id: Option<i64>,
    pub artist_name: Option<String>,
    pub year: Option<i32>,
    pub track_count: u32,
    pub artwork_thumb: Option<String>,
}

#[frb]
#[derive(Clone)]
pub struct FfiAlbumPage {
    pub total: u32,
    pub items: Vec<FfiAlbumRow>,
}

#[frb]
#[derive(Clone)]
pub struct FfiArtistRow {
    pub id: i64,
    pub name: String,
    pub track_count: u32,
    pub artwork_thumb: Option<String>,
}

#[frb]
#[derive(Clone)]
pub struct FfiArtistPage {
    pub total: u32,
    pub items: Vec<FfiArtistRow>,
}

#[frb]
#[derive(Clone)]
pub struct FfiLocalSearchResult {
    pub tracks: Vec<FfiTrackRow>,
    pub albums: Vec<FfiAlbumRow>,
    pub artists: Vec<FfiArtistRow>,
}

#[frb]
#[derive(Clone)]
pub struct FfiOutputDevice {
    pub id: String,
    pub name: String,
    pub is_default: bool,
}

#[frb]
#[derive(Clone)]
pub struct FfiPlaybackSnapshot {
    /// 0=Stopped, 1=Loading, 2=Playing, 3=Paused, 4=Buffering
    pub status: u8,
    pub current_item_id: Option<i64>,
    pub current_track: Option<FfiTrackRow>,
    pub position_ms: u64,
    pub duration_ms: u64,
    pub volume: f32,
    pub shuffle: bool,
    /// 0=Off, 1=All, 2=One
    pub repeat_mode: u8,
    pub output_device: Option<String>,
}

#[frb]
#[derive(Clone)]
pub struct FfiQueueItemRow {
    pub id: i64,
    pub is_priority: bool,
    pub track: FfiTrackRow,
}

#[frb]
#[derive(Clone)]
pub struct FfiQueueWindow {
    pub version: u64,
    pub total_len: u32,
    pub current_index: Option<u32>,
    pub start: u32,
    pub items: Vec<FfiQueueItemRow>,
}

#[frb]
#[derive(Clone)]
pub struct FfiPlaylistRow {
    pub id: i64,
    pub name: String,
    pub track_count: u32,
    pub duration_ms: u64,
    pub artwork_thumb: Option<String>,
}

#[frb]
#[derive(Clone)]
pub struct FfiPlaylistItemRow {
    pub item_id: i64,
    pub track: FfiTrackRow,
}

#[frb]
#[derive(Clone)]
pub struct FfiEqBand {
    pub enabled: bool,
    /// 0=Peaking, 1=LowShelf, 2=HighShelf, 3=LowPass, 4=HighPass
    pub kind: u8,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[frb]
#[derive(Clone)]
pub struct FfiEqParams {
    pub preamp_db: f32,
    pub bands: Vec<FfiEqBand>,
}

#[frb]
#[derive(Clone)]
pub struct FfiCompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub mix: f32,
}

#[frb]
#[derive(Clone)]
pub struct FfiDelayParams {
    pub time_ms: f32,
    pub feedback: f32,
    pub damping_hz: f32,
    pub mix: f32,
}

#[frb]
#[derive(Clone)]
pub struct FfiReverbParams {
    pub room_size: f32,
    pub decay: f32,
    pub predelay_ms: f32,
    pub damping: f32,
    pub width: f32,
    pub mix: f32,
}

#[frb]
#[derive(Clone)]
pub struct FfiStereoParams {
    pub balance: f32,
    pub width: f32,
    pub mono: bool,
    pub swap_lr: bool,
}

#[frb]
#[derive(Clone)]
pub struct FfiFxParams {
    pub version: u16,
    pub eq: Option<FfiEqParams>,
    pub compressor: Option<FfiCompressorParams>,
    pub delay: Option<FfiDelayParams>,
    pub reverb: Option<FfiReverbParams>,
    pub stereo: FfiStereoParams,
    /// 0=Auto, 1=On, 2=Off
    pub limiter: u8,
}

#[frb]
#[derive(Clone)]
pub struct FfiDspParams {
    pub speed: f32,
    pub pitch_cents: i16,
    /// false=Independent, true=Varispeed
    pub varispeed: bool,
    pub gain_db: f32,
    pub replaygain_db: f32,
    pub fx: FfiFxParams,
}

#[frb]
#[derive(Clone)]
pub struct FfiSoundState {
    pub track_id: Option<i64>,
    pub effective: FfiDspParams,
    /// 0=Global, 1=Track, 2=Preset
    pub fx_source_kind: u8,
    pub fx_preset_id: Option<i64>,
    pub loop_a_ms: Option<u64>,
    pub loop_b_ms: Option<u64>,
}

#[frb]
#[derive(Clone)]
pub struct FfiPresetRow {
    pub id: i64,
    pub name: String,
    pub builtin: bool,
    pub params: FfiFxParams,
}

#[frb]
#[derive(Clone)]
pub struct FfiWaveformPeak {
    pub min: i8,
    pub max: i8,
}

#[frb]
#[derive(Clone)]
pub struct FfiScanProgress {
    pub ticket: u64,
    pub scanned: u64,
    pub total: Option<u64>,
    pub added: u64,
    pub updated: u64,
    pub failed: u64,
    pub done: bool,
}

/// Flat event envelope for `flutter_rust_bridge` (avoids requiring Dart `freezed` codegen).
/// `kind`:
/// - `0`: Snapshot (`snapshot`)
/// - `1`: PlaybackSnapshot (`playback`)
/// - `2`: Position (`position_ms`, `timestamp_ms`)
/// - `3`: QueueChanged (`version`)
/// - `4`: LibraryChanged (`version`, `scope`)
/// - `5`: Scan (`scan`)
/// - `6`: Sound (`sound`)
/// - `7`: Levels (`peak_l_db`, `peak_r_db`, `gain_reduction_db`)
/// - `8`: Notice (`notice`)
#[frb]
#[derive(Clone, Default)]
pub struct FfiCoreEvent {
    pub kind: u8,
    pub snapshot: Option<FfiCoreSnapshot>,
    pub playback: Option<FfiPlaybackSnapshot>,
    pub position_ms: Option<u64>,
    pub timestamp_ms: Option<i64>,
    pub version: Option<u64>,
    pub scope: Option<u8>,
    pub scan: Option<FfiScanProgress>,
    pub sound: Option<FfiSoundState>,
    pub peak_l_db: Option<f32>,
    pub peak_r_db: Option<f32>,
    pub gain_reduction_db: Option<f32>,
    pub notice: Option<String>,
}

// ============================================================================
// Lifecycle & Events
// ============================================================================

pub fn start_core(
    data_dir: Option<String>,
    cache_dir: Option<String>,
    db_path: Option<String>,
) -> Result<FfiCoreStartInfo, String> {
    let t0 = Instant::now();
    let host: Arc<dyn PlatformHost> = Arc::new(DesktopHost::new(
        data_dir.map(PathBuf::from),
        cache_dir.map(PathBuf::from),
        db_path.map(PathBuf::from),
    ));
    let core = AetherCore::start(CoreConfig::default(), host).map_err(|e| e.to_string())?;
    let cache_dir_str = core.cache_dir().to_string_lossy().to_string();
    let snapshot = FfiCoreSnapshot {
        library_version: 1,
        queue_version: 0,
        playback: FfiPlaybackSnapshot::from(core.playback().snapshot()),
        sound: FfiSoundState::from(core.sound().state()),
    };

    let mut slot = CORE.write();
    if let Some(old) = slot.replace(core) {
        let _ = old.shutdown();
    }

    Ok(FfiCoreStartInfo {
        cache_dir: cache_dir_str,
        open_ms: t0.elapsed().as_secs_f64() * 1000.0,
        snapshot,
    })
}

pub fn start_background_services() -> Result<(), String> {
    with_core(|c| c.start_background_services())
}

pub fn shutdown_core() -> Result<(), String> {
    if let Some(core) = CORE.write().take() {
        core.shutdown().map_err(|e| e.to_string())?;
    }
    Ok(())
}

pub fn subscribe_events(sink: StreamSink<FfiCoreEvent>) -> Result<(), String> {
    let stream = with_core(|c| c.events())?;
    std::thread::Builder::new()
        .name("aether-ffi-events".to_string())
        .spawn(move || {
            while let Some(ev) = stream.recv() {
                if let Some(mapped) = map_core_event(ev)
                    && sink.add(mapped).is_err()
                {
                    break;
                }
            }
        })
        .map_err(|e| e.to_string())?;
    Ok(())
}

pub fn pick_folder() -> Result<Option<String>, String> {
    aether_core::pick_folder_dialog()
        .map(|opt| opt.map(|p| p.to_string_lossy().to_string()))
        .map_err(|e| e.to_string())
}

// ============================================================================
// Library & Roots
// ============================================================================

pub async fn list_roots() -> Result<Vec<FfiLibraryRoot>, String> {
    let api = with_core(|c| c.library())?;
    let rows = api.list_roots().await.map_err(|e| e.to_string())?;
    Ok(rows
        .into_iter()
        .map(|(id, path, last_scan_at)| FfiLibraryRoot {
            id: id.0,
            path,
            last_scan_at,
        })
        .collect())
}

pub async fn add_root(path: String) -> Result<i64, String> {
    let api = with_core(|c| c.library())?;
    let id = api
        .add_root(RootLocation {
            path,
            bookmark: None,
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(id.0)
}

pub async fn remove_root(root_id: i64) -> Result<(), String> {
    let api = with_core(|c| c.library())?;
    api.remove_root(RootId(root_id))
        .await
        .map_err(|e| e.to_string())
}

pub fn scan_library(full: bool) -> Result<u64, String> {
    let api = with_core(|c| c.library())?;
    let mode = if full {
        ScanMode::Full
    } else {
        ScanMode::Incremental
    };
    Ok(api.scan(mode).0)
}

pub fn cancel_scan(ticket: u64) -> Result<(), String> {
    let api = with_core(|c| c.library())?;
    api.cancel_scan(ScanTicket(ticket));
    Ok(())
}

/// `scope_kind`: 0=Library, 1=Offline, 2=Album, 3=Artist, 4=Playlist
/// `sort`: 0=AddedDesc, 1=Title, 2=Artist, 3=Album, 4=Duration
pub async fn open_track_list(
    scope_kind: u8,
    scope_id: Option<i64>,
    sort: u8,
    filter: Option<String>,
) -> Result<FfiListInfo, String> {
    let api = with_core(|c| c.library())?;
    let scope = match scope_kind {
        1 => TrackScope::Offline,
        2 => TrackScope::Album(AlbumId(scope_id.unwrap_or(0))),
        3 => TrackScope::Artist(ArtistId(scope_id.unwrap_or(0))),
        4 => TrackScope::Playlist(PlaylistId(scope_id.unwrap_or(0))),
        _ => TrackScope::Library,
    };
    let sort_enum = match sort {
        1 => TrackSort::Title,
        2 => TrackSort::Artist,
        3 => TrackSort::Album,
        4 => TrackSort::Duration,
        _ => TrackSort::AddedDesc,
    };
    let info = api
        .open_list(TrackQuery {
            scope,
            sort: sort_enum,
            filter: filter.filter(|s| !s.trim().is_empty()),
        })
        .await
        .map_err(|e| e.to_string())?;
    Ok(FfiListInfo {
        handle: info.handle.0,
        len: info.len,
        library_version: info.library_version,
    })
}

pub async fn fetch_track_rows(
    handle: u64,
    start: u32,
    count: u16,
) -> Result<Vec<FfiTrackRow>, String> {
    let api = with_core(|c| c.library())?;
    let rows = api
        .rows(ListHandle(handle), start, count)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(FfiTrackRow::from).collect())
}

pub fn close_track_list(handle: u64) {
    if let Ok(api) = with_core(|c| c.library()) {
        api.close_list(ListHandle(handle));
    }
}

pub async fn get_track_details(track_id: i64) -> Result<FfiTrackDetails, String> {
    let api = with_core(|c| c.library())?;
    let d = api
        .track_details(TrackId(track_id))
        .await
        .map_err(|e| e.to_string())?;
    Ok(FfiTrackDetails::from(d))
}

/// `sort`: 0=Title, 1=YearDesc, 2=AddedDesc
pub async fn list_albums(sort: u8, start: u32, count: u16) -> Result<FfiAlbumPage, String> {
    let api = with_core(|c| c.library())?;
    let s = match sort {
        1 => AlbumSort::YearDesc,
        2 => AlbumSort::AddedDesc,
        _ => AlbumSort::Title,
    };
    let (total, items) = api
        .albums(s, start, count)
        .await
        .map_err(|e| e.to_string())?;
    Ok(FfiAlbumPage {
        total,
        items: items.into_iter().map(FfiAlbumRow::from).collect(),
    })
}

pub async fn list_artists(start: u32, count: u16) -> Result<FfiArtistPage, String> {
    let api = with_core(|c| c.library())?;
    let (total, items) = api.artists(start, count).await.map_err(|e| e.to_string())?;
    Ok(FfiArtistPage {
        total,
        items: items.into_iter().map(FfiArtistRow::from).collect(),
    })
}

// ============================================================================
// Search
// ============================================================================

pub async fn search_local(text: String, limit: u16) -> Result<FfiLocalSearchResult, String> {
    let api = with_core(|c| c.search())?;
    let res = api.local(text, limit).await.map_err(|e| e.to_string())?;
    Ok(FfiLocalSearchResult::from(res))
}

// ============================================================================
// Playback
// ============================================================================

pub fn play_list(
    handle: u64,
    start_index: u32,
    origin_kind: u8,
    origin_id: Option<i64>,
) -> Result<(), String> {
    let api = with_core(|c| c.playback())?;
    let origin = QueueOrigin {
        kind: QueueOriginKind::from_i64(i64::from(origin_kind)).unwrap_or(QueueOriginKind::Library),
        id: origin_id,
    };
    api.play_list(ListHandle(handle), start_index, origin);
    Ok(())
}

pub fn play_tracks(
    track_ids: Vec<i64>,
    start_index: u32,
    origin_kind: u8,
    origin_id: Option<i64>,
) -> Result<(), String> {
    let api = with_core(|c| c.playback())?;
    let origin = QueueOrigin {
        kind: QueueOriginKind::from_i64(i64::from(origin_kind)).unwrap_or(QueueOriginKind::Manual),
        id: origin_id,
    };
    let ids = track_ids.into_iter().map(TrackId).collect();
    api.play_tracks(ids, start_index, origin);
    Ok(())
}

pub fn play_queue_item(item_id: i64) -> Result<(), String> {
    let api = with_core(|c| c.playback())?;
    api.play_item(QueueItemId(item_id));
    Ok(())
}

pub fn pause_playback() -> Result<(), String> {
    with_core(|c| c.playback().pause())
}

pub fn resume_playback() -> Result<(), String> {
    with_core(|c| c.playback().resume())
}

pub fn toggle_playback() -> Result<(), String> {
    with_core(|c| c.playback().toggle())
}

pub fn next_track() -> Result<(), String> {
    with_core(|c| c.playback().next())
}

pub fn previous_track() -> Result<(), String> {
    with_core(|c| c.playback().previous())
}

pub fn seek_to(ms: u64) -> Result<(), String> {
    with_core(|c| c.playback().seek(ms))
}

pub fn set_volume(v: f32) -> Result<(), String> {
    with_core(|c| c.playback().set_volume(v))
}

pub fn set_output_device(device_id: Option<String>) -> Result<(), String> {
    with_core(|c| c.playback().set_output_device(device_id.map(DeviceId)))
}

pub fn list_output_devices() -> Result<Vec<FfiOutputDevice>, String> {
    with_core(|c| {
        c.playback()
            .output_devices()
            .into_iter()
            .map(FfiOutputDevice::from)
            .collect()
    })
}

pub fn get_playback_snapshot() -> Result<FfiPlaybackSnapshot, String> {
    with_core(|c| FfiPlaybackSnapshot::from(c.playback().snapshot()))
}

// ============================================================================
// Queue
// ============================================================================

pub async fn get_queue_window(start: u32, count: u16) -> Result<FfiQueueWindow, String> {
    let api = with_core(|c| c.queue())?;
    let w = api.window(start, count).await.map_err(|e| e.to_string())?;
    Ok(FfiQueueWindow::from(w))
}

pub fn enqueue_tracks(track_ids: Vec<i64>, play_next: bool) -> Result<(), String> {
    let api = with_core(|c| c.queue())?;
    let pos = if play_next {
        EnqueuePos::Next
    } else {
        EnqueuePos::End
    };
    api.enqueue(track_ids.into_iter().map(TrackId).collect(), pos);
    Ok(())
}

pub fn move_queue_item(item_id: i64, before_item_id: Option<i64>) -> Result<(), String> {
    let api = with_core(|c| c.queue())?;
    api.move_item(QueueItemId(item_id), before_item_id.map(QueueItemId));
    Ok(())
}

pub fn remove_queue_items(item_ids: Vec<i64>) -> Result<(), String> {
    let api = with_core(|c| c.queue())?;
    api.remove(item_ids.into_iter().map(QueueItemId).collect());
    Ok(())
}

pub fn clear_queue() -> Result<(), String> {
    with_core(|c| c.queue().clear())
}

pub fn set_shuffle(on: bool) -> Result<(), String> {
    with_core(|c| c.queue().set_shuffle(on))
}

pub fn set_repeat(mode: u8) -> Result<(), String> {
    let r = RepeatMode::from_i64(i64::from(mode)).unwrap_or(RepeatMode::Off);
    with_core(|c| c.queue().set_repeat(r))
}

// ============================================================================
// Playlists
// ============================================================================

pub async fn list_playlists() -> Result<Vec<FfiPlaylistRow>, String> {
    let api = with_core(|c| c.playlists())?;
    let rows = api.list().await.map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(FfiPlaylistRow::from).collect())
}

pub async fn create_playlist(name: String) -> Result<i64, String> {
    let api = with_core(|c| c.playlists())?;
    let id = api.create(name).await.map_err(|e| e.to_string())?;
    Ok(id.0)
}

pub async fn rename_playlist(id: i64, name: String) -> Result<(), String> {
    let api = with_core(|c| c.playlists())?;
    api.rename(PlaylistId(id), name)
        .await
        .map_err(|e| e.to_string())
}

pub async fn delete_playlist(id: i64) -> Result<(), String> {
    let api = with_core(|c| c.playlists())?;
    api.delete(PlaylistId(id)).await.map_err(|e| e.to_string())
}

pub async fn list_playlist_items(
    playlist_id: i64,
    start: u32,
    count: u16,
) -> Result<Vec<FfiPlaylistItemRow>, String> {
    let api = with_core(|c| c.playlists())?;
    let rows = api
        .list_items(PlaylistId(playlist_id), start, count)
        .await
        .map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(FfiPlaylistItemRow::from).collect())
}

pub async fn add_tracks_to_playlist(
    playlist_id: i64,
    track_ids: Vec<i64>,
    before_item_id: Option<i64>,
) -> Result<(), String> {
    let api = with_core(|c| c.playlists())?;
    api.add_tracks(
        PlaylistId(playlist_id),
        track_ids.into_iter().map(TrackId).collect(),
        before_item_id.map(PlaylistItemId),
    )
    .await
    .map_err(|e| e.to_string())
}

pub async fn move_playlist_items(
    playlist_id: i64,
    item_ids: Vec<i64>,
    before_item_id: Option<i64>,
) -> Result<(), String> {
    let api = with_core(|c| c.playlists())?;
    api.move_items(
        PlaylistId(playlist_id),
        item_ids.into_iter().map(PlaylistItemId).collect(),
        before_item_id.map(PlaylistItemId),
    )
    .await
    .map_err(|e| e.to_string())
}

pub async fn remove_playlist_items(playlist_id: i64, item_ids: Vec<i64>) -> Result<(), String> {
    let api = with_core(|c| c.playlists())?;
    api.remove_items(
        PlaylistId(playlist_id),
        item_ids.into_iter().map(PlaylistItemId).collect(),
    )
    .await
    .map_err(|e| e.to_string())
}

// ============================================================================
// Sound Lab
// ============================================================================

pub fn get_sound_state() -> Result<FfiSoundState, String> {
    with_core(|c| FfiSoundState::from(c.sound().state()))
}

pub fn set_sound_speed(speed: f32, global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    with_core(|c| c.sound().set_speed(speed, scope))
}

pub fn set_sound_pitch(cents: i16, global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    with_core(|c| c.sound().set_pitch(cents, scope))
}

pub fn set_sound_speed_mode(varispeed: bool, global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    let mode = if varispeed {
        SpeedMode::Varispeed
    } else {
        SpeedMode::Independent
    };
    with_core(|c| c.sound().set_speed_mode(mode, scope))
}

pub fn set_sound_gain(db: f32, global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    with_core(|c| c.sound().set_gain(db, scope))
}

pub fn set_sound_fx(fx: FfiFxParams, global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    let domain_fx = FxParams::from(fx);
    with_core(|c| c.sound().set_fx(domain_fx, scope))
}

pub fn set_sound_loop(a_ms: Option<u64>, b_ms: Option<u64>) -> Result<(), String> {
    let region = match (a_ms, b_ms) {
        (Some(a), Some(b)) if b > a => Some(LoopRegion { a_ms: a, b_ms: b }),
        _ => None,
    };
    with_core(|c| c.sound().set_loop(region))
}

pub fn reset_sound(global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    with_core(|c| c.sound().reset(scope))
}

pub fn set_sound_responsive(on: bool) -> Result<(), String> {
    with_core(|c| c.sound().set_responsive(on))
}

pub async fn list_sound_presets() -> Result<Vec<FfiPresetRow>, String> {
    let api = with_core(|c| c.sound())?;
    let rows = api.presets().await.map_err(|e| e.to_string())?;
    Ok(rows.into_iter().map(FfiPresetRow::from).collect())
}

pub async fn save_sound_preset(name: String, fx: FfiFxParams) -> Result<i64, String> {
    let api = with_core(|c| c.sound())?;
    let id = api
        .save_preset(name, FxParams::from(fx))
        .await
        .map_err(|e| e.to_string())?;
    Ok(id.0)
}

pub async fn delete_sound_preset(id: i64) -> Result<(), String> {
    let api = with_core(|c| c.sound())?;
    api.delete_preset(PresetId(id))
        .await
        .map_err(|e| e.to_string())
}

pub fn apply_sound_preset(id: i64, global_scope: bool) -> Result<(), String> {
    let scope = to_sound_scope(global_scope);
    with_core(|c| c.sound().apply_preset(PresetId(id), scope))
}

pub async fn get_track_waveform(
    track_id: i64,
    buckets: u16,
) -> Result<Vec<FfiWaveformPeak>, String> {
    let api = with_core(|c| c.sound())?;
    let peaks = api
        .waveform(TrackId(track_id), buckets)
        .await
        .map_err(|e| e.to_string())?;
    Ok(peaks
        .into_iter()
        .map(|(min, max)| FfiWaveformPeak { min, max })
        .collect())
}

// ============================================================================
// Conversions
// ============================================================================

fn to_sound_scope(global_scope: bool) -> SoundScope {
    if global_scope {
        SoundScope::Global
    } else {
        SoundScope::CurrentTrack
    }
}

fn map_core_event(ev: CoreEvent) -> Option<FfiCoreEvent> {
    match ev {
        CoreEvent::Snapshot(s) => Some(FfiCoreEvent {
            kind: 0,
            snapshot: Some(FfiCoreSnapshot {
                library_version: s.library_version,
                queue_version: s.queue_version,
                playback: FfiPlaybackSnapshot::from(s.playback),
                sound: FfiSoundState::from(s.sound),
            }),
            ..Default::default()
        }),
        CoreEvent::Playback(PlaybackEvent::Snapshot(s)) => Some(FfiCoreEvent {
            kind: 1,
            playback: Some(FfiPlaybackSnapshot::from(*s)),
            ..Default::default()
        }),
        CoreEvent::Playback(PlaybackEvent::Position {
            position_ms,
            timestamp_ms,
        }) => Some(FfiCoreEvent {
            kind: 2,
            position_ms: Some(position_ms),
            timestamp_ms: Some(timestamp_ms),
            ..Default::default()
        }),
        CoreEvent::QueueChanged { version } => Some(FfiCoreEvent {
            kind: 3,
            version: Some(version),
            ..Default::default()
        }),
        CoreEvent::LibraryChanged { version, scope } => Some(FfiCoreEvent {
            kind: 4,
            version: Some(version),
            scope: Some(match scope {
                ChangeScope::All => 0,
                ChangeScope::Tracks => 1,
                ChangeScope::Playlists => 2,
                ChangeScope::Albums => 3,
                ChangeScope::Artists => 4,
            }),
            ..Default::default()
        }),
        CoreEvent::Scan(p) => Some(FfiCoreEvent {
            kind: 5,
            scan: Some(FfiScanProgress::from(p)),
            ..Default::default()
        }),
        CoreEvent::Sound(s) => Some(FfiCoreEvent {
            kind: 6,
            sound: Some(FfiSoundState::from(*s)),
            ..Default::default()
        }),
        CoreEvent::Levels {
            peak_l_db,
            peak_r_db,
            gain_reduction_db,
        } => Some(FfiCoreEvent {
            kind: 7,
            peak_l_db: Some(peak_l_db),
            peak_r_db: Some(peak_r_db),
            gain_reduction_db: Some(gain_reduction_db),
            ..Default::default()
        }),
        CoreEvent::Notice(err) => Some(FfiCoreEvent {
            kind: 8,
            notice: Some(err.to_string()),
            ..Default::default()
        }),
        _ => None,
    }
}

impl From<ScanProgress> for FfiScanProgress {
    fn from(p: ScanProgress) -> Self {
        Self {
            ticket: p.ticket.0,
            scanned: p.scanned,
            total: p.total,
            added: p.added,
            updated: p.updated,
            failed: p.failed,
            done: p.done,
        }
    }
}

impl From<TrackRow> for FfiTrackRow {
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
            availability: match r.availability {
                Availability::Offline => 0,
                Availability::RemoteOnly => 1,
                Availability::Downloading => 2,
                Availability::Missing => 3,
                Availability::Unavailable => 4,
            },
            format_label,
            is_lossless,
            artwork_thumb: r.artwork_thumb,
        }
    }
}

impl From<TrackDetails> for FfiTrackDetails {
    fn from(d: TrackDetails) -> Self {
        Self {
            row: FfiTrackRow::from(d.row),
            album_id: d.album_id.map(|id| id.0),
            track_no: d.track_no,
            disc_no: d.disc_no,
            year: d.year,
            genre: d.genre,
            play_count: d.play_count,
            artwork_large: d.artwork_large,
            media_files: d
                .media_files
                .into_iter()
                .map(|m| FfiMediaFileInfo {
                    id: m.id.0,
                    path: m.path,
                    size_bytes: m.size_bytes,
                    file_ext: m.file_ext,
                    codec: m.codec,
                    is_lossless: m.is_lossless,
                    sample_rate: m.sample_rate,
                    channels: m.channels,
                    bit_depth: m.bit_depth,
                    bitrate_kbps: m.bitrate_kbps,
                })
                .collect(),
        }
    }
}

impl From<AlbumRow> for FfiAlbumRow {
    fn from(a: AlbumRow) -> Self {
        Self {
            id: a.id.0,
            title: a.title,
            artist_id: a.artist_id.map(|id| id.0),
            artist_name: a.artist_name,
            year: a.year,
            track_count: a.track_count,
            artwork_thumb: a.artwork_thumb,
        }
    }
}

impl From<ArtistRow> for FfiArtistRow {
    fn from(a: ArtistRow) -> Self {
        Self {
            id: a.id.0,
            name: a.name,
            track_count: a.track_count,
            artwork_thumb: a.artwork_thumb,
        }
    }
}

impl From<LocalSearchResult> for FfiLocalSearchResult {
    fn from(r: LocalSearchResult) -> Self {
        Self {
            tracks: r.tracks.into_iter().map(FfiTrackRow::from).collect(),
            albums: r.albums.into_iter().map(FfiAlbumRow::from).collect(),
            artists: r.artists.into_iter().map(FfiArtistRow::from).collect(),
        }
    }
}

impl From<OutputDevice> for FfiOutputDevice {
    fn from(d: OutputDevice) -> Self {
        Self {
            id: d.id.0,
            name: d.name,
            is_default: d.is_default,
        }
    }
}

impl From<PlaybackSnapshot> for FfiPlaybackSnapshot {
    fn from(s: PlaybackSnapshot) -> Self {
        Self {
            status: match s.status {
                PlaybackStatus::Stopped => 0,
                PlaybackStatus::Loading => 1,
                PlaybackStatus::Playing => 2,
                PlaybackStatus::Paused => 3,
                PlaybackStatus::Buffering => 4,
            },
            current_item_id: s.current_item.map(|id| id.0),
            current_track: s.current_track.map(FfiTrackRow::from),
            position_ms: s.position_ms,
            duration_ms: s.duration_ms,
            volume: s.volume,
            shuffle: s.shuffle,
            repeat_mode: s.repeat.as_i64() as u8,
            output_device: s.output_device.map(|d| d.0),
        }
    }
}

impl From<QueueItemRow> for FfiQueueItemRow {
    fn from(q: QueueItemRow) -> Self {
        Self {
            id: q.id.0,
            is_priority: q.is_priority,
            track: FfiTrackRow::from(q.track),
        }
    }
}

impl From<QueueWindow> for FfiQueueWindow {
    fn from(w: QueueWindow) -> Self {
        Self {
            version: w.version,
            total_len: w.total_len,
            current_index: w.current_index,
            start: w.start,
            items: w.items.into_iter().map(FfiQueueItemRow::from).collect(),
        }
    }
}

impl From<PlaylistRow> for FfiPlaylistRow {
    fn from(p: PlaylistRow) -> Self {
        Self {
            id: p.id.0,
            name: p.name,
            track_count: p.track_count,
            duration_ms: p.duration_ms,
            artwork_thumb: p.artwork_thumb,
        }
    }
}

impl From<PlaylistItemRow> for FfiPlaylistItemRow {
    fn from(i: PlaylistItemRow) -> Self {
        Self {
            item_id: i.item_id.0,
            track: FfiTrackRow::from(i.track),
        }
    }
}

impl From<EqBand> for FfiEqBand {
    fn from(b: EqBand) -> Self {
        Self {
            enabled: b.enabled,
            kind: match b.kind {
                FilterKind::Peaking => 0,
                FilterKind::LowShelf => 1,
                FilterKind::HighShelf => 2,
                FilterKind::LowPass => 3,
                FilterKind::HighPass => 4,
            },
            freq_hz: b.freq_hz,
            gain_db: b.gain_db,
            q: b.q,
        }
    }
}

impl From<FfiEqBand> for EqBand {
    fn from(b: FfiEqBand) -> Self {
        Self {
            enabled: b.enabled,
            kind: match b.kind {
                1 => FilterKind::LowShelf,
                2 => FilterKind::HighShelf,
                3 => FilterKind::LowPass,
                4 => FilterKind::HighPass,
                _ => FilterKind::Peaking,
            },
            freq_hz: b.freq_hz,
            gain_db: b.gain_db,
            q: b.q,
        }
    }
}

impl From<FxParams> for FfiFxParams {
    fn from(fx: FxParams) -> Self {
        Self {
            version: fx.version,
            eq: fx.eq.map(|e| FfiEqParams {
                preamp_db: e.preamp_db,
                bands: e.bands.into_iter().map(FfiEqBand::from).collect(),
            }),
            compressor: fx.compressor.map(|c| FfiCompressorParams {
                threshold_db: c.threshold_db,
                ratio: c.ratio,
                attack_ms: c.attack_ms,
                release_ms: c.release_ms,
                makeup_db: c.makeup_db,
                mix: c.mix,
            }),
            delay: fx.delay.map(|d| FfiDelayParams {
                time_ms: d.time_ms,
                feedback: d.feedback,
                damping_hz: d.damping_hz,
                mix: d.mix,
            }),
            reverb: fx.reverb.map(|r| FfiReverbParams {
                room_size: r.room_size,
                decay: r.decay,
                predelay_ms: r.predelay_ms,
                damping: r.damping,
                width: r.width,
                mix: r.mix,
            }),
            stereo: FfiStereoParams {
                balance: fx.stereo.balance,
                width: fx.stereo.width,
                mono: fx.stereo.mono,
                swap_lr: fx.stereo.swap_lr,
            },
            limiter: match fx.limiter {
                LimiterMode::Auto => 0,
                LimiterMode::On => 1,
                LimiterMode::Off => 2,
            },
        }
    }
}

impl From<FfiFxParams> for FxParams {
    fn from(fx: FfiFxParams) -> Self {
        Self {
            version: fx.version,
            eq: fx.eq.map(|e| {
                let mut bands = default_eq_bands();
                for (dst, src) in bands.iter_mut().zip(e.bands) {
                    *dst = EqBand::from(src);
                }
                EqParams {
                    preamp_db: e.preamp_db,
                    bands,
                }
            }),
            compressor: fx.compressor.map(|c| CompressorParams {
                threshold_db: c.threshold_db,
                ratio: c.ratio,
                attack_ms: c.attack_ms,
                release_ms: c.release_ms,
                makeup_db: c.makeup_db,
                mix: c.mix,
            }),
            delay: fx.delay.map(|d| DelayParams {
                time_ms: d.time_ms,
                feedback: d.feedback,
                damping_hz: d.damping_hz,
                mix: d.mix,
            }),
            reverb: fx.reverb.map(|r| ReverbParams {
                room_size: r.room_size,
                decay: r.decay,
                predelay_ms: r.predelay_ms,
                damping: r.damping,
                width: r.width,
                mix: r.mix,
            }),
            stereo: StereoParams {
                balance: fx.stereo.balance,
                width: fx.stereo.width,
                mono: fx.stereo.mono,
                swap_lr: fx.stereo.swap_lr,
            },
            limiter: match fx.limiter {
                1 => LimiterMode::On,
                2 => LimiterMode::Off,
                _ => LimiterMode::Auto,
            },
        }
    }
}

impl From<DspParams> for FfiDspParams {
    fn from(d: DspParams) -> Self {
        Self {
            speed: d.speed,
            pitch_cents: d.pitch_cents,
            varispeed: d.speed_mode == SpeedMode::Varispeed,
            gain_db: d.gain_db,
            replaygain_db: d.replaygain_db,
            fx: FfiFxParams::from(d.fx),
        }
    }
}

impl From<SoundState> for FfiSoundState {
    fn from(s: SoundState) -> Self {
        let (fx_source_kind, fx_preset_id) = match s.fx_source {
            FxSource::Global => (0, None),
            FxSource::Track => (1, None),
            FxSource::Preset(id) => (2, Some(id.0)),
        };
        Self {
            track_id: s.track.map(|id| id.0),
            effective: FfiDspParams::from(s.effective),
            fx_source_kind,
            fx_preset_id,
            loop_a_ms: s.loop_region.map(|r| r.a_ms),
            loop_b_ms: s.loop_region.map(|r| r.b_ms),
        }
    }
}

impl From<PresetRow> for FfiPresetRow {
    fn from(p: PresetRow) -> Self {
        Self {
            id: p.id.0,
            name: p.name,
            builtin: p.builtin,
            params: FfiFxParams::from(p.params),
        }
    }
}
