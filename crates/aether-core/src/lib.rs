pub mod apis;
pub mod desktop_host;
pub mod event_bus;
pub mod host;
pub mod lists;
pub mod playback;
pub mod queue_mgr;
pub mod sound_ctrl;

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use aether_db::Db;
use aether_db::repo::{playback_state, roots};
use aether_domain::{CoreError, CoreSnapshot, FormatPreference, ScanMode, ScanTicket};
use aether_library::LibraryWatcher;
use parking_lot::Mutex;

pub use apis::{
    AuthApi, LibraryApi, OfflineApi, PlaybackApi, PlaylistApi, QueueApi, SearchApi, SoundApi,
};
pub use desktop_host::{DesktopHost, pick_folder_dialog};
pub use event_bus::{EventBus, EventStream};
pub use host::{
    InMemorySecretStore, MediaKey, MediaSessionBridge, NoopMediaSession, NowPlaying, PlatformHost,
    PlatformPaths, SecretStore, TestHost,
};
pub use playback::{OutputFactory, default_cpal_output_factory};
pub use sound_ctrl::default_eq_bands;

#[derive(Debug, Clone)]
pub struct CoreConfig {
    pub cache_limit_bytes: u64,
    pub download_concurrency: u8,
    pub scan_threads: Option<u8>,
    pub format_pref: FormatPreference,
}

impl Default for CoreConfig {
    fn default() -> Self {
        Self {
            cache_limit_bytes: 4 * 1024 * 1024 * 1024, // 4 GiB default unpinned cache limit
            download_concurrency: 3,
            scan_threads: None,
            format_pref: FormatPreference::PreferFlacLossless,
        }
    }
}

pub(crate) struct CoreInner {
    pub(crate) cfg: CoreConfig,
    pub(crate) host: Arc<dyn PlatformHost>,
    pub(crate) db: Arc<Db>,
    pub(crate) bus: Arc<EventBus>,
    pub(crate) lists: Arc<lists::ListRegistry>,
    pub(crate) queue: Arc<queue_mgr::QueueManager>,
    pub(crate) sound: Arc<sound_ctrl::SoundController>,
    pub(crate) playback: Arc<playback::PlaybackController>,
    pub(crate) library_version: AtomicU64,
    pub(crate) next_ticket: AtomicU64,
    pub(crate) cache_limit_bytes: AtomicU64,
    pub(crate) scan_cancels: Mutex<HashMap<ScanTicket, Arc<AtomicBool>>>,
    pub(crate) watcher: Mutex<Option<LibraryWatcher>>,
}

impl CoreInner {
    pub(crate) fn library_version(&self) -> u64 {
        self.library_version.load(Ordering::Acquire)
    }

    pub(crate) fn bump_library_version(&self) -> u64 {
        self.library_version.fetch_add(1, Ordering::AcqRel) + 1
    }

    pub(crate) fn snapshot(&self) -> CoreSnapshot {
        CoreSnapshot {
            library_version: self.library_version(),
            queue_version: self.queue.version(),
            playback: self.playback.snapshot(),
            sound: self.sound.state(),
        }
    }

    pub(crate) fn restart_watcher(self: &Arc<Self>) {
        let mut slot = self.watcher.lock();
        *slot = None;

        let dirs: Vec<(aether_domain::RootId, PathBuf)> = self
            .db
            .readers()
            .read(roots::list)
            .unwrap_or_default()
            .into_iter()
            .filter(|r| r.enabled && r.watch)
            .map(|r| (r.id, PathBuf::from(r.path)))
            .filter(|(_, p)| p.is_dir())
            .collect();

        if dirs.is_empty() {
            return;
        }

        match LibraryWatcher::start(dirs) {
            Ok(w) => {
                let rx = w.receiver().clone();
                let weak = Arc::downgrade(self);
                let _ = std::thread::Builder::new()
                    .name("aether-watch-pump".to_string())
                    .spawn(move || {
                        while rx.recv().is_ok() {
                            // Drain coalesced events before starting incremental scan.
                            while rx.try_recv().is_ok() {}
                            let Some(inner) = weak.upgrade() else {
                                break;
                            };
                            let api = LibraryApi { inner };
                            let _ = api.scan(ScanMode::Incremental);
                        }
                    });
                *slot = Some(w);
            }
            Err(e) => {
                tracing::warn!(error = %e, "failed to start library filesystem watcher");
            }
        }
    }
}

/// Single entry-point facade for all UI frontends (desktop & mobile).
pub struct AetherCore {
    inner: Arc<CoreInner>,
}

impl AetherCore {
    /// Cold-start core initialization (budget <= 50 ms):
    /// opens SQLite, runs migrations, restores playback state and queue.
    /// Does NOT scan filesystem, touch network, or open audio output device (opened lazily on first Play).
    pub fn start(cfg: CoreConfig, host: Arc<dyn PlatformHost>) -> Result<Self, CoreError> {
        Self::start_with_output_factory(cfg, host, default_cpal_output_factory())
    }

    pub fn start_with_output_factory(
        cfg: CoreConfig,
        host: Arc<dyn PlatformHost>,
        output_factory: OutputFactory,
    ) -> Result<Self, CoreError> {
        let paths = host.paths();
        let _ = std::fs::create_dir_all(&paths.data_dir);
        let _ = std::fs::create_dir_all(&paths.cache_dir);

        let db = Arc::new(Db::open(paths.db_path()).map_err(|e| CoreError::Db(e.to_string()))?);
        let stored_pb = db
            .readers()
            .read(playback_state::load)
            .map_err(|e| CoreError::Db(e.to_string()))?;

        let bus = Arc::new(EventBus::new());
        let lists = Arc::new(lists::ListRegistry::new());
        let queue = Arc::new(queue_mgr::QueueManager::restore(
            Arc::clone(&db),
            stored_pb.queue_version,
            stored_pb.current_item_id,
            stored_pb.shuffle,
            stored_pb.repeat_mode,
        )?);
        let sound = Arc::new(sound_ctrl::SoundController::init(
            Arc::clone(&db),
            paths.cache_dir.clone(),
        )?);
        let playback = playback::PlaybackController::restore(
            Arc::clone(&db),
            Arc::clone(&host),
            Arc::clone(&bus),
            Arc::clone(&queue),
            Arc::clone(&sound),
            output_factory,
            &stored_pb,
        )?;

        let persisted_limit = db
            .readers()
            .read(|conn| aether_db::repo::settings::get(conn, "cache.limit_bytes"))
            .ok()
            .flatten()
            .and_then(|s| s.parse::<u64>().ok())
            .unwrap_or(cfg.cache_limit_bytes);

        let inner = Arc::new(CoreInner {
            cfg,
            host,
            db,
            bus,
            lists,
            queue,
            sound,
            playback,
            library_version: AtomicU64::new(1),
            next_ticket: AtomicU64::new(1),
            cache_limit_bytes: AtomicU64::new(persisted_limit),
            scan_cancels: Mutex::new(HashMap::new()),
            watcher: Mutex::new(None),
        });

        Ok(Self { inner })
    }

    /// Starts filesystem watchers and triggers an incremental background scan.
    /// Designed to be called ~2 seconds after the UI first frame renders (Section 2.5).
    pub fn start_background_services(&self) {
        self.inner.restart_watcher();
        let has_roots = self
            .inner
            .db
            .readers()
            .read(roots::list)
            .map(|v| v.iter().any(|r| r.enabled))
            .unwrap_or(false);
        if has_roots {
            let _ = self.library().scan(ScanMode::Incremental);
        }
    }

    pub fn cache_dir(&self) -> PathBuf {
        self.inner.host.paths().cache_dir
    }

    pub fn events(&self) -> EventStream {
        self.inner.bus.subscribe(self.inner.snapshot())
    }

    pub fn library(&self) -> LibraryApi {
        LibraryApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn search(&self) -> SearchApi {
        SearchApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn playback(&self) -> PlaybackApi {
        PlaybackApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn queue(&self) -> QueueApi {
        QueueApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn playlists(&self) -> PlaylistApi {
        PlaylistApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn offline(&self) -> OfflineApi {
        OfflineApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn auth(&self) -> AuthApi {
        AuthApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn sound(&self) -> SoundApi {
        SoundApi {
            inner: Arc::clone(&self.inner),
        }
    }

    pub fn shutdown(self) -> Result<(), CoreError> {
        // Cancel active scans and stop watchers first.
        for tok in self.inner.scan_cancels.lock().values() {
            tok.store(true, Ordering::Relaxed);
        }
        *self.inner.watcher.lock() = None;
        self.inner.lists.clear();
        self.inner.playback.shutdown();

        if let Ok(inner) = Arc::try_unwrap(self.inner)
            && let Ok(db) = Arc::try_unwrap(inner.db)
        {
            db.shutdown().map_err(|e| CoreError::Db(e.to_string()))?;
        }
        Ok(())
    }
}
