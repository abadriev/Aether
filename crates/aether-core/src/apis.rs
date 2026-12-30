use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{SystemTime, UNIX_EPOCH};

use aether_db::repo::{albums, artists, cache, downloads, playlists, roots, tracks};
use aether_domain::{
    AlbumRow, AlbumSort, ArtistRow, AuthState, CacheUsage, ChangeScope, CoreError, CoreEvent,
    DeviceId, DownloadJobId, DownloadJobRow, EnqueuePos, ExportRequest, ExportTicket, FxParams,
    ImportTicket, JobFilter, ListHandle, ListInfo, LocalSearchResult, LoopRegion, OutputDevice,
    PlaybackSnapshot, PlaylistId, PlaylistItemId, PlaylistItemRow, PlaylistKind, PlaylistRow,
    PresetId, PresetRow, ProviderId, QueueItemId, QueueOrigin, QueueOriginKind, QueueWindow,
    RemoteKey, RepeatMode, RootId, RootLocation, ScanMode, ScanProgress, ScanTicket, SearchTicket,
    SoundScope, SoundState, SpeedMode, StemMix, StemTicket, TrackDetails, TrackId, TrackQuery,
    TrackRow,
};
use aether_library::{ScanConfig, Scanner};
use std::sync::atomic::AtomicBool;

use crate::CoreInner;

// ============================================================================
// LibraryApi
// ============================================================================

#[derive(Clone)]
pub struct LibraryApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl LibraryApi {
    pub async fn list_roots(&self) -> Result<Vec<(RootId, String, Option<i64>)>, CoreError> {
        let rows = self
            .inner
            .db
            .readers()
            .read(roots::list)
            .map_err(|e| CoreError::Db(e.to_string()))?;
        Ok(rows
            .into_iter()
            .map(|r| (r.id, r.path, r.last_scan_at))
            .collect())
    }

    pub async fn add_root(&self, loc: RootLocation) -> Result<RootId, CoreError> {
        let path = PathBuf::from(&loc.path);
        if !path.is_dir() {
            return Err(CoreError::InvalidArgument(format!(
                "library root is not a directory: {}",
                loc.path
            )));
        }
        let canonical = std::fs::canonicalize(&path)
            .unwrap_or(path)
            .to_string_lossy()
            .to_string();
        // Strip Windows verbatim prefix `\\?\` for clean display & compatibility.
        let clean_path = canonical
            .strip_prefix(r"\\?\")
            .unwrap_or(&canonical)
            .to_string();
        let loc_clean = RootLocation {
            path: clean_path,
            bookmark: loc.bookmark,
        };
        let id = self
            .inner
            .db
            .writer()
            .exec(move |tx| roots::add(tx, &loc_clean))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        self.inner.restart_watcher();
        let ver = self.inner.bump_library_version();
        self.inner.bus.emit_library_changed(ver, ChangeScope::All);
        Ok(id)
    }

    pub async fn remove_root(&self, id: RootId) -> Result<(), CoreError> {
        self.inner
            .db
            .writer()
            .exec(move |tx| {
                let _ = tracks::remove_root_media(tx, id)?;
                roots::remove(tx, id)?;
                Ok(())
            })
            .map_err(|e| CoreError::Db(e.to_string()))?;
        self.inner.restart_watcher();
        let ver = self.inner.bump_library_version();
        self.inner.bus.emit_library_changed(ver, ChangeScope::All);
        Ok(())
    }

    pub fn scan(&self, mode: ScanMode) -> ScanTicket {
        let ticket = ScanTicket(self.inner.next_ticket.fetch_add(1, Ordering::Relaxed));
        let cancel = Arc::new(AtomicBool::new(false));
        self.inner
            .scan_cancels
            .lock()
            .insert(ticket, Arc::clone(&cancel));

        let inner = Arc::clone(&self.inner);
        std::thread::Builder::new()
            .name(format!("aether-scan-{}", ticket.0))
            .spawn(move || {
                let roots_list = inner
                    .db
                    .readers()
                    .read(roots::list)
                    .unwrap_or_default()
                    .into_iter()
                    .filter(|r| r.enabled)
                    .collect::<Vec<_>>();

                let scan_cfg = ScanConfig {
                    cache_dir: inner.host.paths().cache_dir.clone(),
                    mode,
                    threads: inner.cfg.scan_threads.map(usize::from),
                    ticket,
                };

                let mut total_scanned = 0u64;
                let mut total_added = 0u64;
                let mut total_updated = 0u64;
                let mut total_failed = 0u64;

                for root in roots_list {
                    if cancel.load(Ordering::Relaxed) {
                        break;
                    }
                    let root_path = PathBuf::from(&root.path);
                    if !root_path.is_dir() {
                        continue;
                    }
                    let bus = Arc::clone(&inner.bus);
                    let base_scanned = total_scanned;
                    let base_added = total_added;
                    let base_updated = total_updated;
                    let base_failed = total_failed;

                    match Scanner::scan_root(
                        &inner.db,
                        root.id,
                        root_path,
                        &scan_cfg,
                        Arc::clone(&cancel),
                        |p| {
                            bus.emit(CoreEvent::Scan(ScanProgress {
                                ticket,
                                scanned: base_scanned + p.scanned,
                                total: p.total.map(|t| base_scanned + t),
                                added: base_added + p.added,
                                updated: base_updated + p.updated,
                                failed: base_failed + p.failed,
                                done: false,
                            }));
                        },
                    ) {
                        Ok(summary) => {
                            total_scanned += summary.walked;
                            total_added += summary.added;
                            total_updated += summary.updated;
                            total_failed += summary.failed;
                            if summary.added > 0
                                || summary.updated > 0
                                || summary.moved > 0
                                || summary.removed > 0
                            {
                                let ver = inner.bump_library_version();
                                inner.bus.emit_library_changed(ver, ChangeScope::All);
                            }
                        }
                        Err(e) => {
                            inner.bus.emit(CoreEvent::Notice(CoreError::Io(format!(
                                "scan failed for {}: {e}",
                                root.path
                            ))));
                        }
                    }
                }

                inner.scan_cancels.lock().remove(&ticket);
                inner.bus.emit(CoreEvent::Scan(ScanProgress {
                    ticket,
                    scanned: total_scanned,
                    total: Some(total_scanned),
                    added: total_added,
                    updated: total_updated,
                    failed: total_failed,
                    done: true,
                }));
            })
            .ok();

        ticket
    }

    pub fn cancel_scan(&self, ticket: ScanTicket) {
        if let Some(tok) = self.inner.scan_cancels.lock().get(&ticket) {
            tok.store(true, Ordering::Relaxed);
        }
    }

    pub async fn open_list(&self, q: TrackQuery) -> Result<ListInfo, CoreError> {
        let ids = self
            .inner
            .db
            .readers()
            .read(|conn| tracks::open_list_ids(conn, &q))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let (handle, len) = self.inner.lists.insert(ids);
        Ok(ListInfo {
            handle,
            len,
            library_version: self.inner.library_version(),
        })
    }

    pub async fn rows(
        &self,
        h: ListHandle,
        start: u32,
        count: u16,
    ) -> Result<Vec<TrackRow>, CoreError> {
        let Some(slice) = self.inner.lists.slice(h, start, count) else {
            return Err(CoreError::NotFound);
        };
        if slice.is_empty() {
            return Ok(Vec::new());
        }
        self.inner
            .db
            .readers()
            .read(|conn| tracks::fetch_rows_by_ids(conn, &slice))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub fn close_list(&self, h: ListHandle) {
        self.inner.lists.remove(h);
    }

    pub async fn track_details(&self, id: TrackId) -> Result<TrackDetails, CoreError> {
        self.inner
            .db
            .readers()
            .read(|conn| tracks::get_details(conn, id))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub async fn albums(
        &self,
        sort: AlbumSort,
        start: u32,
        count: u16,
    ) -> Result<(u32, Vec<AlbumRow>), CoreError> {
        self.inner
            .db
            .readers()
            .read(|conn| albums::list(conn, sort, start, count))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub async fn artists(
        &self,
        start: u32,
        count: u16,
    ) -> Result<(u32, Vec<ArtistRow>), CoreError> {
        self.inner
            .db
            .readers()
            .read(|conn| artists::list(conn, start, count))
            .map_err(|e| CoreError::Db(e.to_string()))
    }
}

// ============================================================================
// SearchApi
// ============================================================================

#[derive(Clone)]
pub struct SearchApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl SearchApi {
    pub async fn local(&self, text: String, limit: u16) -> Result<LocalSearchResult, CoreError> {
        self.inner
            .db
            .readers()
            .read_interruptible_search(|conn| {
                tracks::search_local(conn, &text, limit.clamp(1, 250))
            })
            .map_err(|e| match e {
                aether_db::DbError::Interrupted => CoreError::Cancelled,
                other => CoreError::Db(other.to_string()),
            })
    }

    pub fn remote(&self, _text: String, providers: Vec<ProviderId>) -> SearchTicket {
        let ticket = SearchTicket(self.inner.next_ticket.fetch_add(1, Ordering::Relaxed));
        for p in providers {
            self.inner.bus.emit(CoreEvent::RemoteSearch {
                ticket,
                provider: p,
                result: Err(CoreError::Unsupported(
                    "remote providers are implemented in Stage 5".to_string(),
                )),
            });
        }
        ticket
    }
}

// ============================================================================
// PlaybackApi
// ============================================================================

#[derive(Clone)]
pub struct PlaybackApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl PlaybackApi {
    pub fn play_list(&self, h: ListHandle, start_index: u32, origin: QueueOrigin) {
        let Some(ids) = self.inner.lists.all_ids(h) else {
            self.inner.bus.emit(CoreEvent::Notice(CoreError::NotFound));
            return;
        };
        self.play_tracks(ids, start_index, origin);
    }

    pub fn play_tracks(&self, ids: Vec<TrackId>, start_index: u32, origin: QueueOrigin) {
        if ids.is_empty() {
            return;
        }
        match self
            .inner
            .queue
            .replace_and_select(ids, start_index, origin)
        {
            Ok((selected, ver)) => {
                self.inner
                    .bus
                    .emit(CoreEvent::QueueChanged { version: ver });
                if let Some((item, tid)) = selected {
                    self.inner.playback.load_and_play(item, tid, 0, true);
                }
            }
            Err(e) => {
                self.inner.bus.emit(CoreEvent::Notice(e));
            }
        }
    }

    pub fn play_remote(&self, _key: RemoteKey) {
        self.inner
            .bus
            .emit(CoreEvent::Notice(CoreError::Unsupported(
                "remote streaming playback is implemented in Stage 6".to_string(),
            )));
    }

    pub fn play_item(&self, item: QueueItemId) {
        self.inner.playback.play_item(item, 0, true);
    }

    pub fn pause(&self) {
        self.inner.playback.pause();
    }

    pub fn resume(&self) {
        self.inner.playback.resume();
    }

    pub fn toggle(&self) {
        self.inner.playback.toggle();
    }

    pub fn next(&self) {
        self.inner.playback.next();
    }

    pub fn previous(&self) {
        self.inner.playback.previous();
    }

    pub fn seek(&self, ms: u64) {
        self.inner.playback.seek(ms);
    }

    pub fn set_volume(&self, v: f32) {
        self.inner.playback.set_volume(v);
    }

    pub fn set_output_device(&self, id: Option<DeviceId>) {
        self.inner.playback.set_output_device(id);
    }

    pub fn output_devices(&self) -> Vec<OutputDevice> {
        self.inner.playback.output_devices()
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        self.inner.playback.snapshot()
    }
}

// ============================================================================
// QueueApi
// ============================================================================

#[derive(Clone)]
pub struct QueueApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl QueueApi {
    pub async fn window(&self, start: u32, count: u16) -> Result<QueueWindow, CoreError> {
        self.inner.queue.window(start, count)
    }

    pub fn enqueue(&self, ids: Vec<TrackId>, at: EnqueuePos) {
        let origin = QueueOrigin {
            kind: QueueOriginKind::Manual,
            id: None,
        };
        match self.inner.queue.enqueue(ids, at, origin) {
            Ok(ver) => {
                self.inner
                    .bus
                    .emit(CoreEvent::QueueChanged { version: ver });
                self.inner.playback.preload_next();
                self.inner.playback.persist_state();
            }
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn move_item(&self, item: QueueItemId, before: Option<QueueItemId>) {
        match self.inner.queue.move_item(item, before) {
            Ok(ver) => {
                self.inner
                    .bus
                    .emit(CoreEvent::QueueChanged { version: ver });
                self.inner.playback.preload_next();
                self.inner.playback.persist_state();
            }
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn remove(&self, items: Vec<QueueItemId>) {
        match self.inner.queue.remove(items) {
            Ok(ver) => {
                self.inner
                    .bus
                    .emit(CoreEvent::QueueChanged { version: ver });
                self.inner.playback.preload_next();
                self.inner.playback.persist_state();
            }
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn clear(&self) {
        self.inner.playback.stop();
        match self.inner.queue.clear() {
            Ok(ver) => {
                self.inner
                    .bus
                    .emit(CoreEvent::QueueChanged { version: ver });
                self.inner.playback.emit_snapshot_and_smtc();
                self.inner.playback.persist_state();
            }
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_shuffle(&self, on: bool) {
        match self.inner.queue.set_shuffle(on) {
            Ok(ver) => {
                self.inner
                    .bus
                    .emit(CoreEvent::QueueChanged { version: ver });
                self.inner.playback.preload_next();
                self.inner.playback.emit_snapshot_and_smtc();
                self.inner.playback.persist_state();
            }
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_repeat(&self, mode: RepeatMode) {
        self.inner.queue.set_repeat(mode);
        self.inner.playback.preload_next();
        self.inner.playback.emit_snapshot_and_smtc();
        self.inner.playback.persist_state();
    }
}

// ============================================================================
// PlaylistApi
// ============================================================================

#[derive(Clone)]
pub struct PlaylistApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl PlaylistApi {
    pub async fn list(&self) -> Result<Vec<PlaylistRow>, CoreError> {
        self.inner
            .db
            .readers()
            .read(playlists::list)
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub async fn list_items(
        &self,
        id: PlaylistId,
        start: u32,
        count: u16,
    ) -> Result<Vec<PlaylistItemRow>, CoreError> {
        self.inner
            .db
            .readers()
            .read(|conn| playlists::list_items(conn, id, start, count))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub async fn create(&self, name: String) -> Result<PlaylistId, CoreError> {
        let clean = name.trim().to_string();
        if clean.is_empty() {
            return Err(CoreError::InvalidArgument(
                "playlist name is empty".to_string(),
            ));
        }
        let now = unix_ms();
        let id = self
            .inner
            .db
            .writer()
            .exec(move |tx| playlists::create(tx, &clean, PlaylistKind::Manual, now))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let ver = self.inner.bump_library_version();
        self.inner
            .bus
            .emit_library_changed(ver, ChangeScope::Playlists);
        Ok(id)
    }

    pub async fn rename(&self, id: PlaylistId, name: String) -> Result<(), CoreError> {
        let clean = name.trim().to_string();
        if clean.is_empty() {
            return Err(CoreError::InvalidArgument(
                "playlist name is empty".to_string(),
            ));
        }
        let now = unix_ms();
        self.inner
            .db
            .writer()
            .exec(move |tx| playlists::rename(tx, id, &clean, now))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let ver = self.inner.bump_library_version();
        self.inner
            .bus
            .emit_library_changed(ver, ChangeScope::Playlists);
        Ok(())
    }

    pub async fn delete(&self, id: PlaylistId) -> Result<(), CoreError> {
        self.inner
            .db
            .writer()
            .exec(move |tx| playlists::delete(tx, id))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let ver = self.inner.bump_library_version();
        self.inner
            .bus
            .emit_library_changed(ver, ChangeScope::Playlists);
        Ok(())
    }

    pub async fn add_tracks(
        &self,
        id: PlaylistId,
        ids: Vec<TrackId>,
        before: Option<PlaylistItemId>,
    ) -> Result<(), CoreError> {
        let now = unix_ms();
        self.inner
            .db
            .writer()
            .exec(move |tx| {
                playlists::add_tracks(tx, id, &ids, before, now)?;
                Ok(())
            })
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let ver = self.inner.bump_library_version();
        self.inner
            .bus
            .emit_library_changed(ver, ChangeScope::Playlists);
        Ok(())
    }

    pub async fn move_items(
        &self,
        id: PlaylistId,
        items: Vec<PlaylistItemId>,
        before: Option<PlaylistItemId>,
    ) -> Result<(), CoreError> {
        let now = unix_ms();
        self.inner
            .db
            .writer()
            .exec(move |tx| playlists::move_items(tx, id, &items, before, now))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let ver = self.inner.bump_library_version();
        self.inner
            .bus
            .emit_library_changed(ver, ChangeScope::Playlists);
        Ok(())
    }

    pub async fn remove_items(
        &self,
        id: PlaylistId,
        items: Vec<PlaylistItemId>,
    ) -> Result<(), CoreError> {
        let now = unix_ms();
        self.inner
            .db
            .writer()
            .exec(move |tx| playlists::remove_items(tx, id, &items, now))
            .map_err(|e| CoreError::Db(e.to_string()))?;
        let ver = self.inner.bump_library_version();
        self.inner
            .bus
            .emit_library_changed(ver, ChangeScope::Playlists);
        Ok(())
    }

    pub fn import(&self, _url: String) -> ImportTicket {
        let ticket = ImportTicket(self.inner.next_ticket.fetch_add(1, Ordering::Relaxed));
        self.inner
            .bus
            .emit(CoreEvent::Notice(CoreError::Unsupported(
                "remote playlist import is implemented in Stage 5".to_string(),
            )));
        ticket
    }
}

// ============================================================================
// OfflineApi (DB queries active; download manager wired in Stage 6)
// ============================================================================

#[derive(Clone)]
pub struct OfflineApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl OfflineApi {
    pub async fn add_remote_to_library(&self, _key: RemoteKey) -> Result<TrackId, CoreError> {
        Err(CoreError::Unsupported(
            "remote offline downloads are implemented in Stage 6".to_string(),
        ))
    }

    pub fn pause(&self, _job: DownloadJobId) {}
    pub fn resume(&self, _job: DownloadJobId) {}
    pub fn cancel(&self, _job: DownloadJobId) {}
    pub fn retry(&self, _job: DownloadJobId) {}
    pub fn pause_all(&self) {}
    pub fn resume_all(&self) {}

    pub async fn jobs(&self, filter: JobFilter) -> Result<Vec<DownloadJobRow>, CoreError> {
        self.inner
            .db
            .readers()
            .read(|conn| downloads::list(conn, filter))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub async fn cache_usage(&self) -> Result<CacheUsage, CoreError> {
        let limit = self.inner.cache_limit_bytes.load(Ordering::Acquire);
        self.inner
            .db
            .readers()
            .read(|conn| cache::usage(conn, limit))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub async fn set_cache_limit(&self, bytes: u64) -> Result<(), CoreError> {
        self.inner.cache_limit_bytes.store(bytes, Ordering::Release);
        let s = bytes.to_string();
        self.inner
            .db
            .writer()
            .exec(move |tx| aether_db::repo::settings::set(tx, "cache.limit_bytes", &s))
            .map_err(|e| CoreError::Db(e.to_string()))
    }
}

// ============================================================================
// AuthApi (ready for Stage 5 optional user servers)
// ============================================================================

#[derive(Clone)]
pub struct AuthApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl AuthApi {
    pub async fn login(&self, _p: ProviderId) -> Result<(), CoreError> {
        Err(CoreError::Unsupported(
            "optional provider auth is implemented in Stage 5".to_string(),
        ))
    }

    pub fn deliver_redirect(&self, _url: String) {}

    pub async fn logout(&self, p: ProviderId) -> Result<(), CoreError> {
        self.inner.bus.emit(CoreEvent::Auth {
            provider: p,
            state: AuthState::SignedOut,
        });
        Ok(())
    }

    pub fn state(&self, _p: ProviderId) -> AuthState {
        AuthState::SignedOut
    }
}

// ============================================================================
// SoundApi (Section 7.4)
// ============================================================================

#[derive(Clone)]
pub struct SoundApi {
    pub(crate) inner: Arc<CoreInner>,
}

impl SoundApi {
    pub fn state(&self) -> SoundState {
        self.inner.sound.state()
    }

    pub fn set_speed(&self, speed: f32, scope: SoundScope) {
        match self.inner.sound.set_speed(speed, scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_pitch(&self, cents: i16, scope: SoundScope) {
        match self.inner.sound.set_pitch(cents, scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_speed_mode(&self, mode: SpeedMode, scope: SoundScope) {
        match self.inner.sound.set_speed_mode(mode, scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_gain(&self, db: f32, scope: SoundScope) {
        match self.inner.sound.set_gain(db, scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_fx(&self, fx: FxParams, scope: SoundScope) {
        match self.inner.sound.set_fx(fx, scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_loop(&self, region: Option<LoopRegion>) {
        match self.inner.sound.set_loop(region) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn reset(&self, scope: SoundScope) {
        match self.inner.sound.reset(scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub fn set_responsive(&self, on: bool) {
        self.inner.playback.set_responsive(on);
    }

    pub async fn presets(&self) -> Result<Vec<PresetRow>, CoreError> {
        self.inner.sound.list_presets()
    }

    pub async fn save_preset(&self, name: String, fx: FxParams) -> Result<PresetId, CoreError> {
        self.inner.sound.save_preset(name, fx)
    }

    pub async fn delete_preset(&self, id: PresetId) -> Result<(), CoreError> {
        self.inner.sound.delete_preset(id)
    }

    pub fn apply_preset(&self, id: PresetId, scope: SoundScope) {
        match self.inner.sound.apply_preset(id, scope) {
            Ok(st) => self.inner.playback.apply_sound_state(&st),
            Err(e) => self.inner.bus.emit(CoreEvent::Notice(e)),
        }
    }

    pub async fn waveform(&self, id: TrackId, buckets: u16) -> Result<Vec<(i8, i8)>, CoreError> {
        let (path, _) = self.inner.playback.resolve_track_file(id)?;
        let sound = Arc::clone(&self.inner.sound);
        tokio::task::spawn_blocking(move || sound.waveform_for_file(&path, buckets))
            .await
            .map_err(|e| CoreError::Io(e.to_string()))?
    }

    pub fn separate_stems(&self, _id: TrackId) -> StemTicket {
        let ticket = StemTicket(self.inner.next_ticket.fetch_add(1, Ordering::Relaxed));
        self.inner
            .bus
            .emit(CoreEvent::Notice(CoreError::Unsupported(
                "AI stem separation is implemented in Stage 7".to_string(),
            )));
        ticket
    }

    pub fn set_stem_mix(&self, _mix: StemMix) {}

    pub fn export(&self, _id: TrackId, _req: ExportRequest) -> ExportTicket {
        let ticket = ExportTicket(self.inner.next_ticket.fetch_add(1, Ordering::Relaxed));
        self.inner
            .bus
            .emit(CoreEvent::Notice(CoreError::Unsupported(
                "offline track export with FX is implemented in Stage 7".to_string(),
            )));
        ticket
    }
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
