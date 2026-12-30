use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use aether_audio::{MediaSource, PlatformMediaRef};
use aether_domain::{CoreError, NetworkState, PlaybackStatus, PowerState};
use parking_lot::RwLock;
use zeroize::Zeroizing;

#[derive(Debug, Clone)]
pub struct PlatformPaths {
    pub data_dir: PathBuf,
    pub cache_dir: PathBuf,
    pub temp_dir: PathBuf,
    /// Optional explicit SQLite database path override (used for tests and benchmarks).
    pub db_path_override: Option<PathBuf>,
}

impl PlatformPaths {
    pub fn db_path(&self) -> PathBuf {
        self.db_path_override
            .clone()
            .unwrap_or_else(|| self.data_dir.join("aether.db"))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NowPlaying {
    pub title: String,
    pub artist: String,
    pub album: Option<String>,
    pub artwork_path: Option<PathBuf>,
    pub duration_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MediaKey {
    Play,
    Pause,
    Toggle,
    Next,
    Previous,
    Stop,
    SeekToMs(u64),
}

pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<String>>, CoreError>;
    fn set(&self, key: &str, value: &str) -> Result<(), CoreError>;
    fn delete(&self, key: &str) -> Result<(), CoreError>;
}

pub trait MediaSessionBridge: Send + Sync {
    fn set_now_playing(&self, np: &NowPlaying);
    fn set_status(&self, status: PlaybackStatus, position_ms: u64);
    fn set_handler(&self, handler: Box<dyn Fn(MediaKey) + Send + Sync>);
}

pub trait PlatformHost: Send + Sync + 'static {
    fn paths(&self) -> PlatformPaths;
    fn secrets(&self) -> Arc<dyn SecretStore>;
    fn media_session(&self) -> Arc<dyn MediaSessionBridge>;
    fn open_url(&self, url: &str) -> Result<(), CoreError>;
    fn open_platform_media(&self, r: &PlatformMediaRef) -> Result<Box<dyn MediaSource>, CoreError>;
    fn network_state(&self) -> NetworkState;
    fn power_state(&self) -> PowerState;
    fn request_background_audio(&self) -> Result<(), CoreError>;
}

#[derive(Default)]
pub struct InMemorySecretStore {
    inner: RwLock<HashMap<String, Zeroizing<String>>>,
}

impl SecretStore for InMemorySecretStore {
    fn get(&self, key: &str) -> Result<Option<Zeroizing<String>>, CoreError> {
        Ok(self.inner.read().get(key).cloned())
    }

    fn set(&self, key: &str, value: &str) -> Result<(), CoreError> {
        self.inner
            .write()
            .insert(key.to_string(), Zeroizing::new(value.to_string()));
        Ok(())
    }

    fn delete(&self, key: &str) -> Result<(), CoreError> {
        self.inner.write().remove(key);
        Ok(())
    }
}

#[derive(Default)]
pub struct NoopMediaSession;

impl MediaSessionBridge for NoopMediaSession {
    fn set_now_playing(&self, _np: &NowPlaying) {}
    fn set_status(&self, _status: PlaybackStatus, _position_ms: u64) {}
    fn set_handler(&self, _handler: Box<dyn Fn(MediaKey) + Send + Sync>) {}
}

/// Deterministic in-memory `PlatformHost` for integration tests and headless CLI tools.
pub struct TestHost {
    paths: PlatformPaths,
    secrets: Arc<dyn SecretStore>,
    media: Arc<dyn MediaSessionBridge>,
}

impl TestHost {
    pub fn new(base_dir: PathBuf) -> Self {
        Self {
            paths: PlatformPaths {
                data_dir: base_dir.join("data"),
                cache_dir: base_dir.join("cache"),
                temp_dir: base_dir.join("tmp"),
                db_path_override: None,
            },
            secrets: Arc::new(InMemorySecretStore::default()),
            media: Arc::new(NoopMediaSession),
        }
    }

    pub fn with_db_path(mut self, db_path: PathBuf) -> Self {
        self.paths.db_path_override = Some(db_path);
        self
    }
}

impl PlatformHost for TestHost {
    fn paths(&self) -> PlatformPaths {
        self.paths.clone()
    }

    fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    fn media_session(&self) -> Arc<dyn MediaSessionBridge> {
        Arc::clone(&self.media)
    }

    fn open_url(&self, _url: &str) -> Result<(), CoreError> {
        Ok(())
    }

    fn open_platform_media(&self, r: &PlatformMediaRef) -> Result<Box<dyn MediaSource>, CoreError> {
        Err(CoreError::Unsupported(format!(
            "platform media not supported in TestHost: {}",
            r.uri
        )))
    }

    fn network_state(&self) -> NetworkState {
        NetworkState::Unmetered
    }

    fn power_state(&self) -> PowerState {
        PowerState::Normal
    }

    fn request_background_audio(&self) -> Result<(), CoreError> {
        Ok(())
    }
}
