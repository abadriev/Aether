use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aether_audio::{
    AudioEngine, AudioOutput, CpalOutput, DefaultSourceOpener, EngineCommand, EngineConfig,
    EngineEvent, EngineState, ResampleQuality, SourceSpec, list_output_devices,
};
use aether_db::Db;
use aether_db::repo::{
    history, media_files, playback_state as db_pb, roots as db_roots, tracks as db_tracks,
};
use aether_domain::{
    CoreError, CoreEvent, DeviceId, MediaFileKind, OutputDevice, PlaybackEvent, PlaybackSnapshot,
    PlaybackStatus, QueueItemId, SessionId, TrackId, TrackRow,
};
use crossbeam_channel::{Receiver, bounded};
use parking_lot::{Mutex, RwLock};

use crate::event_bus::EventBus;
use crate::host::{MediaKey, NowPlaying, PlatformHost};
use crate::queue_mgr::QueueManager;
use crate::sound_ctrl::SoundController;

/// Factory creating an `AudioOutput` when the audio engine is lazily spawned.
pub type OutputFactory =
    Arc<dyn Fn(Option<DeviceId>, Arc<AtomicBool>) -> Box<dyn AudioOutput> + Send + Sync + 'static>;

pub fn default_cpal_output_factory() -> OutputFactory {
    Arc::new(|device_id, lost| Box::new(CpalOutput::new(device_id, lost)))
}

struct PlaybackInner {
    status: PlaybackStatus,
    current_track: Option<TrackRow>,
    position_ms: u64,
    duration_ms: u64,
    volume: f32,
    output_device: Option<DeviceId>,
    active_session: Option<(SessionId, QueueItemId, TrackId)>,
    preloaded_session: Option<(SessionId, QueueItemId, TrackId)>,
    responsive_mode: bool,
    last_persisted_at: Instant,
}

/// Orchestrates lazy `AudioEngine` spawning, gapless preloading, SMTC updates, and state persistence.
pub struct PlaybackController {
    db: Arc<Db>,
    host: Arc<dyn PlatformHost>,
    bus: Arc<EventBus>,
    queue: Arc<QueueManager>,
    sound: Arc<SoundController>,
    output_factory: OutputFactory,
    next_session: AtomicU64,
    inner: RwLock<PlaybackInner>,
    engine_slot: Mutex<Option<EngineRuntime>>,
}

struct EngineRuntime {
    engine: AudioEngine,
    event_thread: Option<JoinHandle<()>>,
}

impl PlaybackController {
    pub fn restore(
        db: Arc<Db>,
        host: Arc<dyn PlatformHost>,
        bus: Arc<EventBus>,
        queue: Arc<QueueManager>,
        sound: Arc<SoundController>,
        output_factory: OutputFactory,
        stored: &db_pb::StoredPlaybackState,
    ) -> Result<Arc<Self>, CoreError> {
        let current_track = match queue.current_entry() {
            Some((_, tid)) => db
                .readers()
                .read(|conn| db_tracks::fetch_rows_by_ids(conn, &[tid]))
                .map_err(|e| CoreError::Db(e.to_string()))?
                .into_iter()
                .next(),
            None => None,
        };
        let duration_ms = current_track
            .as_ref()
            .map(|t| u64::from(t.duration_ms))
            .unwrap_or(0);

        if let Some(ref tr) = current_track {
            let rg = load_replaygain(&db, tr.id);
            let _ = sound.on_track_changed(Some(tr.id), rg);
        }

        let ctrl = Arc::new(Self {
            db,
            host: Arc::clone(&host),
            bus,
            queue,
            sound,
            output_factory,
            next_session: AtomicU64::new(1),
            inner: RwLock::new(PlaybackInner {
                status: PlaybackStatus::Stopped,
                current_track,
                position_ms: stored.position_ms.min(duration_ms),
                duration_ms,
                volume: stored.volume.clamp(0.0, 1.0),
                output_device: stored.output_device.clone(),
                active_session: None,
                preloaded_session: None,
                responsive_mode: false,
                last_persisted_at: Instant::now(),
            }),
            engine_slot: Mutex::new(None),
        });

        // Wire OS media keys (SMTC / Now Playing) directly to PlaybackController.
        let weak = Arc::downgrade(&ctrl);
        host.media_session().set_handler(Box::new(move |key| {
            if let Some(c) = weak.upgrade() {
                match key {
                    MediaKey::Play => c.resume(),
                    MediaKey::Pause => c.pause(),
                    MediaKey::Toggle => c.toggle(),
                    MediaKey::Next => c.next(),
                    MediaKey::Previous => c.previous(),
                    MediaKey::Stop => c.stop(),
                    MediaKey::SeekToMs(ms) => c.seek(ms),
                }
            }
        }));

        Ok(ctrl)
    }

    pub fn snapshot(&self) -> PlaybackSnapshot {
        let g = self.inner.read();
        PlaybackSnapshot {
            status: g.status,
            current_item: self.queue.current_item(),
            current_track: g.current_track.clone(),
            position_ms: g.position_ms,
            duration_ms: g.duration_ms,
            volume: g.volume,
            shuffle: self.queue.shuffle(),
            repeat: self.queue.repeat(),
            output_device: g.output_device.clone(),
        }
    }

    pub fn output_devices(&self) -> Vec<OutputDevice> {
        list_output_devices()
    }

    /// Resolves the best local or cached physical audio path for `track_id` (strictly FLAC-first).
    pub fn resolve_track_file(&self, track_id: TrackId) -> Result<(PathBuf, f32), CoreError> {
        let cache_dir = self.host.paths().cache_dir;
        self.db
            .readers()
            .read(|conn| {
                let mf = media_files::best_for_track(conn, track_id)?
                    .ok_or(aether_db::DbError::NotFound)?;
                let abs = match mf.kind {
                    MediaFileKind::Local => {
                        let p = PathBuf::from(&mf.path);
                        if p.is_absolute() {
                            p
                        } else if let Some(root_id) = mf.root_id {
                            let roots = db_roots::list(conn)?;
                            let root = roots
                                .into_iter()
                                .find(|r| r.id == root_id)
                                .ok_or(aether_db::DbError::NotFound)?;
                            PathBuf::from(root.path).join(&mf.path)
                        } else {
                            p
                        }
                    }
                    MediaFileKind::Cached => {
                        let p = PathBuf::from(&mf.path);
                        if p.is_absolute() {
                            p
                        } else {
                            cache_dir.join(&mf.path)
                        }
                    }
                };
                let rg = db_tracks::get_details(conn, track_id)
                    .ok()
                    .and_then(|d| d.replaygain_track_db.or(d.replaygain_album_db))
                    .unwrap_or(0.0);
                Ok((abs, rg))
            })
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    fn ensure_engine(self: &Arc<Self>) -> Result<(), CoreError> {
        let mut slot = self.engine_slot.lock();
        if slot.is_some() {
            return Ok(());
        }

        let (device_id, vol, responsive) = {
            let g = self.inner.read();
            (g.output_device.clone(), g.volume, g.responsive_mode)
        };
        let (ev_tx, ev_rx) = bounded::<EngineEvent>(256);
        let device_lost = Arc::new(AtomicBool::new(false));
        let output = (self.output_factory)(device_id.clone(), Arc::clone(&device_lost));

        let engine = AudioEngine::spawn_with_device_lost(
            EngineConfig {
                ring_ms: 300,
                device: device_id,
                resample: ResampleQuality::High,
            },
            Arc::new(DefaultSourceOpener),
            output,
            device_lost,
            ev_tx,
        )
        .map_err(|e| CoreError::Audio(e.to_string()))?;

        engine.send(EngineCommand::SetVolume(volume_curve(vol)));
        if responsive {
            engine.send(EngineCommand::SetResponsive(true));
        }
        let sound_state = self.sound.state();
        engine.send(EngineCommand::SetDsp(Box::new(sound_state.effective)));
        engine.send(EngineCommand::SetLoop(sound_state.loop_region));

        let weak = Arc::downgrade(self);
        let event_thread = thread::Builder::new()
            .name("aether-playback-ev".to_string())
            .spawn(move || run_engine_event_loop(ev_rx, weak))
            .ok();

        *slot = Some(EngineRuntime {
            engine,
            event_thread,
        });
        Ok(())
    }

    fn send_engine(&self, cmd: EngineCommand) {
        if let Some(ref rt) = *self.engine_slot.lock() {
            rt.engine.send(cmd);
        }
    }

    pub fn play_item(self: &Arc<Self>, item: QueueItemId, start_ms: u64, autoplay: bool) {
        let Some(track_id) = self.queue.track_for_item(item) else {
            return;
        };
        self.queue.set_current_item(Some(item));
        self.load_and_play(item, track_id, start_ms, autoplay);
    }

    pub fn load_and_play(
        self: &Arc<Self>,
        item: QueueItemId,
        track_id: TrackId,
        start_ms: u64,
        autoplay: bool,
    ) {
        let (path, rg_db) = match self.resolve_track_file(track_id) {
            Ok(v) => v,
            Err(e) => {
                self.bus.emit(CoreEvent::Notice(e));
                return;
            }
        };
        if !path.exists() {
            self.bus.emit(CoreEvent::Notice(CoreError::Io(format!(
                "audio file missing on disk: {}",
                path.display()
            ))));
            return;
        }

        if let Err(e) = self.ensure_engine() {
            self.bus.emit(CoreEvent::Notice(e));
            return;
        }

        let track_row = self
            .db
            .readers()
            .read(|conn| db_tracks::fetch_rows_by_ids(conn, &[track_id]))
            .ok()
            .and_then(|mut v| v.pop());

        let sound_state = match self.sound.on_track_changed(Some(track_id), rg_db) {
            Ok(st) => st,
            Err(e) => {
                self.bus.emit(CoreEvent::Notice(e));
                self.sound.state()
            }
        };

        let sid = SessionId(self.next_session.fetch_add(1, Ordering::Relaxed));
        let dur = track_row
            .as_ref()
            .map(|t| u64::from(t.duration_ms))
            .unwrap_or(0);

        {
            let mut g = self.inner.write();
            g.status = if autoplay {
                PlaybackStatus::Loading
            } else {
                PlaybackStatus::Paused
            };
            g.current_track = track_row.clone();
            g.position_ms = start_ms;
            g.duration_ms = dur;
            g.active_session = Some((sid, item, track_id));
            g.preloaded_session = None;
        }

        // Apply per-track DSP + loop BEFORE loading so the first frame uses correct FX.
        self.send_engine(EngineCommand::SetDsp(Box::new(sound_state.effective)));
        self.send_engine(EngineCommand::SetLoop(sound_state.loop_region));
        self.send_engine(EngineCommand::Load {
            session: sid,
            source: SourceSpec::File(path),
            start_ms,
            autoplay,
            gain_db: rg_db,
        });

        self.bus.emit(CoreEvent::Sound(Box::new(sound_state)));
        self.emit_snapshot_and_smtc();
        self.persist_state();
        self.preload_next();

        // Record play count + playback history asynchronously.
        let now = unix_ms();
        let _ = self.db.writer().exec(move |tx| {
            let _ = db_tracks::increment_play_count(tx, track_id, now);
            let _ = history::record_play(tx, track_id, now, 0, false);
            Ok(())
        });
    }

    pub fn preload_next(&self) {
        if self.engine_slot.lock().is_none() {
            return;
        }
        let Some((next_item, next_track)) = self.queue.peek_next(false) else {
            self.inner.write().preloaded_session = None;
            self.send_engine(EngineCommand::CancelPreload);
            return;
        };
        let Ok((path, rg_db)) = self.resolve_track_file(next_track) else {
            return;
        };
        if !path.exists() {
            return;
        }
        let sid = SessionId(self.next_session.fetch_add(1, Ordering::Relaxed));
        self.inner.write().preloaded_session = Some((sid, next_item, next_track));
        self.send_engine(EngineCommand::Preload {
            session: sid,
            source: SourceSpec::File(path),
            gain_db: rg_db,
        });
    }

    pub fn pause(&self) {
        self.send_engine(EngineCommand::Pause);
        {
            let mut g = self.inner.write();
            if g.status == PlaybackStatus::Playing || g.status == PlaybackStatus::Loading {
                g.status = PlaybackStatus::Paused;
            }
        }
        self.emit_snapshot_and_smtc();
        self.persist_state();
    }

    pub fn resume(self: &Arc<Self>) {
        let has_active = self.inner.read().active_session.is_some();
        if has_active && self.engine_slot.lock().is_some() {
            self.send_engine(EngineCommand::Play);
            self.inner.write().status = PlaybackStatus::Playing;
            self.emit_snapshot_and_smtc();
            return;
        }

        // Lazy start after cold restore: resume current queue item from persisted position.
        if let Some((item, tid)) = self.queue.current_entry() {
            let pos = self.inner.read().position_ms;
            self.load_and_play(item, tid, pos, true);
        }
    }

    pub fn toggle(self: &Arc<Self>) {
        let st = self.inner.read().status;
        if st == PlaybackStatus::Playing || st == PlaybackStatus::Loading {
            self.pause();
        } else {
            self.resume();
        }
    }

    pub fn stop(&self) {
        self.send_engine(EngineCommand::Stop);
        {
            let mut g = self.inner.write();
            g.status = PlaybackStatus::Stopped;
            g.position_ms = 0;
            g.active_session = None;
            g.preloaded_session = None;
        }
        self.emit_snapshot_and_smtc();
        self.persist_state();
    }

    pub fn next(self: &Arc<Self>) {
        if let Some((item, tid)) = self.queue.peek_next(true) {
            self.queue.set_current_item(Some(item));
            self.load_and_play(item, tid, 0, true);
        } else {
            self.stop();
        }
    }

    pub fn previous(self: &Arc<Self>) {
        // Section 2.4.2: previous() with position > 3 s seeks to track start.
        let pos = self.inner.read().position_ms;
        if pos > 3000 {
            self.seek(0);
            return;
        }
        if let Some((item, tid)) = self.queue.peek_previous() {
            self.queue.set_current_item(Some(item));
            self.load_and_play(item, tid, 0, true);
        }
    }

    pub fn seek(&self, ms: u64) {
        let clamped = {
            let mut g = self.inner.write();
            let c = if g.duration_ms > 0 {
                ms.min(g.duration_ms)
            } else {
                ms
            };
            g.position_ms = c;
            c
        };
        self.send_engine(EngineCommand::Seek { ms: clamped });
        self.bus.emit(CoreEvent::Playback(PlaybackEvent::Position {
            position_ms: clamped,
            timestamp_ms: unix_ms(),
        }));
    }

    pub fn set_volume(&self, v: f32) {
        let clamped = v.clamp(0.0, 1.0);
        self.inner.write().volume = clamped;
        self.send_engine(EngineCommand::SetVolume(volume_curve(clamped)));
        self.emit_snapshot_and_smtc();
        self.persist_state();
    }

    pub fn set_output_device(&self, id: Option<DeviceId>) {
        self.inner.write().output_device = id.clone();
        self.send_engine(EngineCommand::SetDevice(id));
        self.emit_snapshot_and_smtc();
        self.persist_state();
    }

    pub fn apply_sound_state(&self, state: &aether_domain::SoundState) {
        self.send_engine(EngineCommand::SetDsp(Box::new(state.effective)));
        self.send_engine(EngineCommand::SetLoop(state.loop_region));
        self.bus.emit(CoreEvent::Sound(Box::new(state.clone())));
    }

    pub fn set_responsive(&self, on: bool) {
        self.inner.write().responsive_mode = on;
        self.send_engine(EngineCommand::SetResponsive(on));
    }

    pub fn emit_snapshot_and_smtc(&self) {
        let snap = self.snapshot();
        self.bus
            .emit(CoreEvent::Playback(PlaybackEvent::Snapshot(Box::new(
                snap.clone(),
            ))));

        if let Some(ref tr) = snap.current_track {
            let artwork_path = tr
                .artwork_thumb
                .as_ref()
                .map(|rel| self.host.paths().cache_dir.join(rel))
                .filter(|p| p.exists());
            self.host.media_session().set_now_playing(&NowPlaying {
                title: tr.title.clone(),
                artist: tr.artist_display.clone(),
                album: tr.album_title.clone(),
                artwork_path,
                duration_ms: snap.duration_ms,
            });
        }
        self.host
            .media_session()
            .set_status(snap.status, snap.position_ms);
    }

    pub fn persist_state(&self) {
        let g = self.inner.read();
        let st = db_pb::StoredPlaybackState {
            current_item_id: self.queue.current_item(),
            position_ms: g.position_ms,
            shuffle: self.queue.shuffle(),
            repeat_mode: self.queue.repeat(),
            volume: g.volume,
            output_device: g.output_device.clone(),
            queue_version: self.queue.version(),
            updated_at: unix_ms(),
        };
        drop(g);
        let _ = self.db.writer().exec(move |tx| db_pb::save(tx, &st));
    }

    pub fn shutdown(&self) {
        self.persist_state();
        if let Some(mut rt) = self.engine_slot.lock().take() {
            rt.engine.shutdown();
            if let Some(h) = rt.event_thread.take() {
                let _ = h.join();
            }
        }
    }

    fn handle_engine_event(self: &Arc<Self>, ev: EngineEvent) {
        match ev {
            EngineEvent::State { state, .. } => {
                let mapped = match state {
                    EngineState::Idle | EngineState::Stopped => PlaybackStatus::Stopped,
                    EngineState::Loading => PlaybackStatus::Loading,
                    EngineState::Playing => PlaybackStatus::Playing,
                    EngineState::Paused => PlaybackStatus::Paused,
                };
                self.inner.write().status = mapped;
                self.emit_snapshot_and_smtc();
            }
            EngineEvent::Started {
                session,
                duration_ms,
                ..
            } => {
                let mut g = self.inner.write();
                if g.active_session.map(|s| s.0) == Some(session)
                    && let Some(d) = duration_ms
                    && d > 0
                {
                    g.duration_ms = d;
                }
                drop(g);
                self.emit_snapshot_and_smtc();
            }
            EngineEvent::Position { session, ms, .. } => {
                let should_persist = {
                    let mut g = self.inner.write();
                    if g.active_session.map(|s| s.0) != Some(session) {
                        return;
                    }
                    g.position_ms = ms;
                    if g.last_persisted_at.elapsed() >= Duration::from_secs(10) {
                        g.last_persisted_at = Instant::now();
                        true
                    } else {
                        false
                    }
                };
                self.bus.emit(CoreEvent::Playback(PlaybackEvent::Position {
                    position_ms: ms,
                    timestamp_ms: unix_ms(),
                }));
                if should_persist {
                    self.persist_state();
                }
            }
            EngineEvent::Transitioned { to, .. } => {
                // Gapless transition actually sounded on output.
                let transitioned = {
                    let mut g = self.inner.write();
                    if let Some((psid, pitem, ptid)) = g.preloaded_session
                        && psid == to
                    {
                        g.active_session = Some((psid, pitem, ptid));
                        g.preloaded_session = None;
                        g.position_ms = 0;
                        Some((pitem, ptid))
                    } else {
                        None
                    }
                };
                if let Some((item, tid)) = transitioned {
                    self.queue.set_current_item(Some(item));
                    let tr = self
                        .db
                        .readers()
                        .read(|conn| db_tracks::fetch_rows_by_ids(conn, &[tid]))
                        .ok()
                        .and_then(|mut v| v.pop());
                    let rg = load_replaygain(&self.db, tid);
                    {
                        let mut g = self.inner.write();
                        g.duration_ms = tr.as_ref().map(|t| u64::from(t.duration_ms)).unwrap_or(0);
                        g.current_track = tr;
                    }
                    if let Ok(st) = self.sound.on_track_changed(Some(tid), rg) {
                        self.apply_sound_state(&st);
                    }
                    self.emit_snapshot_and_smtc();
                    self.persist_state();
                    self.preload_next();

                    let now = unix_ms();
                    let _ = self.db.writer().exec(move |tx| {
                        let _ = db_tracks::increment_play_count(tx, tid, now);
                        let _ = history::record_play(tx, tid, now, 0, false);
                        Ok(())
                    });
                }
            }
            EngineEvent::Ended { session } => {
                let is_active = self.inner.read().active_session.map(|s| s.0) == Some(session);
                if !is_active {
                    return;
                }
                if let Some((next_item, next_tid)) = self.queue.peek_next(false) {
                    self.queue.set_current_item(Some(next_item));
                    self.load_and_play(next_item, next_tid, 0, true);
                } else {
                    {
                        let mut g = self.inner.write();
                        g.status = PlaybackStatus::Stopped;
                        g.position_ms = 0;
                        g.active_session = None;
                    }
                    self.emit_snapshot_and_smtc();
                    self.persist_state();
                }
            }
            EngineEvent::Buffering { on, .. } => {
                let mut g = self.inner.write();
                g.status = if on {
                    PlaybackStatus::Buffering
                } else {
                    PlaybackStatus::Playing
                };
                drop(g);
                self.emit_snapshot_and_smtc();
            }
            EngineEvent::Error { error, .. } => {
                self.bus
                    .emit(CoreEvent::Notice(CoreError::Audio(error.to_string())));
            }
            EngineEvent::Levels {
                peak_l_db,
                peak_r_db,
                gain_reduction_db,
            } => {
                self.bus.emit(CoreEvent::Levels {
                    peak_l_db,
                    peak_r_db,
                    gain_reduction_db,
                });
            }
            EngineEvent::DeviceLost | EngineEvent::DevicesChanged => {
                self.emit_snapshot_and_smtc();
            }
            EngineEvent::Stats(_) | EngineEvent::LoopWrapped { .. } => {}
        }
    }
}

fn run_engine_event_loop(rx: Receiver<EngineEvent>, weak: std::sync::Weak<PlaybackController>) {
    while let Ok(ev) = rx.recv() {
        let Some(ctrl) = weak.upgrade() else {
            break;
        };
        ctrl.handle_engine_event(ev);
    }
}

/// Perceptual volume curve (`v^2`) applied in core rather than UI.
fn volume_curve(v: f32) -> f32 {
    let c = v.clamp(0.0, 1.0);
    c * c
}

fn load_replaygain(db: &Db, track_id: TrackId) -> f32 {
    db.readers()
        .read(|conn| db_tracks::get_details(conn, track_id))
        .ok()
        .and_then(|d| d.replaygain_track_db.or(d.replaygain_album_db))
        .unwrap_or(0.0)
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
