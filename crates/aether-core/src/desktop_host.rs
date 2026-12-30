use std::path::PathBuf;
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use std::time::Duration;

use aether_audio::{MediaSource, PlatformMediaRef};
use aether_domain::{CoreError, NetworkState, PlaybackStatus, PowerState};
use crossbeam_channel::{Sender, bounded};
use parking_lot::Mutex;

use crate::host::{
    InMemorySecretStore, MediaKey, MediaSessionBridge, NowPlaying, PlatformHost, PlatformPaths,
    SecretStore,
};

enum SmtcCmd {
    Metadata(NowPlaying),
    Status(PlaybackStatus, u64),
    SetHandler(Box<dyn Fn(MediaKey) + Send + Sync>),
    Shutdown,
}

/// Desktop media session bridge backed by `souvlaki` (Windows SMTC / macOS Now Playing / Linux MPRIS).
pub struct DesktopMediaSession {
    tx: Sender<SmtcCmd>,
    _thread: Mutex<Option<JoinHandle<()>>>,
}

impl DesktopMediaSession {
    pub fn start() -> Self {
        let (tx, rx) = bounded::<SmtcCmd>(64);
        let handle = thread::Builder::new()
            .name("aether-smtc".to_string())
            .spawn(move || run_smtc_loop(rx))
            .ok();
        Self {
            tx,
            _thread: Mutex::new(handle),
        }
    }
}

impl Drop for DesktopMediaSession {
    fn drop(&mut self) {
        let _ = self.tx.try_send(SmtcCmd::Shutdown);
        if let Some(h) = self._thread.lock().take() {
            let _ = h.join();
        }
    }
}

impl MediaSessionBridge for DesktopMediaSession {
    fn set_now_playing(&self, np: &NowPlaying) {
        let _ = self.tx.try_send(SmtcCmd::Metadata(np.clone()));
    }

    fn set_status(&self, status: PlaybackStatus, position_ms: u64) {
        let _ = self.tx.try_send(SmtcCmd::Status(status, position_ms));
    }

    fn set_handler(&self, handler: Box<dyn Fn(MediaKey) + Send + Sync>) {
        let _ = self.tx.try_send(SmtcCmd::SetHandler(handler));
    }
}

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
type MediaKeyHandler = Box<dyn Fn(MediaKey) + Send + Sync>;

#[cfg(any(target_os = "windows", target_os = "macos", target_os = "linux"))]
fn run_smtc_loop(rx: crossbeam_channel::Receiver<SmtcCmd>) {
    use souvlaki::{MediaControlEvent, MediaControls, MediaMetadata, MediaPlayback, MediaPosition};

    let handler_slot: Arc<Mutex<Option<MediaKeyHandler>>> = Arc::new(Mutex::new(None));

    #[cfg(target_os = "windows")]
    let hidden_hwnd = create_hidden_smtc_window();

    #[cfg(target_os = "windows")]
    let hwnd_opt = hidden_hwnd.map(|h| h as *mut std::ffi::c_void);
    #[cfg(not(target_os = "windows"))]
    let hwnd_opt: Option<*mut std::ffi::c_void> = None;

    let mut controls = {
        let cfg = souvlaki::PlatformConfig {
            dbus_name: "aether_music_player",
            display_name: "Aether",
            hwnd: hwnd_opt,
        };
        match MediaControls::new(cfg) {
            Ok(mut c) => {
                let slot = Arc::clone(&handler_slot);
                let _ = c.attach(move |ev| {
                    let key = match ev {
                        MediaControlEvent::Play => Some(MediaKey::Play),
                        MediaControlEvent::Pause => Some(MediaKey::Pause),
                        MediaControlEvent::Toggle => Some(MediaKey::Toggle),
                        MediaControlEvent::Next => Some(MediaKey::Next),
                        MediaControlEvent::Previous => Some(MediaKey::Previous),
                        MediaControlEvent::Stop => Some(MediaKey::Stop),
                        MediaControlEvent::SetPosition(MediaPosition(dur)) => {
                            Some(MediaKey::SeekToMs(dur.as_millis() as u64))
                        }
                        _ => None,
                    };
                    if let Some(k) = key
                        && let Some(ref cb) = *slot.lock()
                    {
                        cb(k);
                    }
                });
                Some(c)
            }
            Err(e) => {
                tracing::debug!(error = %e, "SMTC/MediaControls unavailable in this session");
                None
            }
        }
    };

    loop {
        #[cfg(target_os = "windows")]
        pump_windows_messages();

        match rx.recv_timeout(Duration::from_millis(50)) {
            Ok(SmtcCmd::SetHandler(cb)) => {
                *handler_slot.lock() = Some(cb);
            }
            Ok(SmtcCmd::Metadata(np)) => {
                if let Some(ref mut c) = controls {
                    let cover_uri = np.artwork_path.as_ref().map(|p| {
                        let s = p.to_string_lossy().replace('\\', "/");
                        if s.starts_with('/') {
                            format!("file://{s}")
                        } else {
                            format!("file:///{s}")
                        }
                    });
                    let meta = MediaMetadata {
                        title: Some(&np.title),
                        artist: Some(&np.artist),
                        album: np.album.as_deref(),
                        cover_url: cover_uri.as_deref(),
                        duration: if np.duration_ms > 0 {
                            Some(Duration::from_millis(np.duration_ms))
                        } else {
                            None
                        },
                    };
                    let _ = c.set_metadata(meta);
                }
            }
            Ok(SmtcCmd::Status(status, pos_ms)) => {
                if let Some(ref mut c) = controls {
                    let progress = Some(MediaPosition(Duration::from_millis(pos_ms)));
                    let pb = match status {
                        PlaybackStatus::Playing => MediaPlayback::Playing { progress },
                        PlaybackStatus::Paused | PlaybackStatus::Buffering => {
                            MediaPlayback::Paused { progress }
                        }
                        PlaybackStatus::Stopped | PlaybackStatus::Loading => MediaPlayback::Stopped,
                    };
                    let _ = c.set_playback(pb);
                }
            }
            Ok(SmtcCmd::Shutdown) | Err(crossbeam_channel::RecvTimeoutError::Disconnected) => {
                break;
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
        }
    }

    drop(controls);
    #[cfg(target_os = "windows")]
    if let Some(hwnd) = hidden_hwnd {
        destroy_hidden_smtc_window(hwnd);
    }
}

#[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
fn run_smtc_loop(rx: crossbeam_channel::Receiver<SmtcCmd>) {
    while let Ok(cmd) = rx.recv() {
        if matches!(cmd, SmtcCmd::Shutdown) {
            break;
        }
    }
}

#[cfg(target_os = "windows")]
fn create_hidden_smtc_window() -> Option<isize> {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, WINDOW_EX_STYLE, WS_OVERLAPPED,
    };
    use windows::core::w;

    // Static built-in window class avoids registering a custom WNDCLASS per thread.
    let hwnd: HWND = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("STATIC"),
            w!("AetherSMTC"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    }
    .ok()?;
    if hwnd.0.is_null() {
        None
    } else {
        Some(hwnd.0 as isize)
    }
}

#[cfg(target_os = "windows")]
fn pump_windows_messages() {
    use windows::Win32::UI::WindowsAndMessaging::{
        DispatchMessageW, MSG, PM_REMOVE, PeekMessageW, TranslateMessage,
    };
    unsafe {
        let mut msg = MSG::default();
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}

#[cfg(target_os = "windows")]
fn destroy_hidden_smtc_window(hwnd_raw: isize) {
    use windows::Win32::Foundation::HWND;
    use windows::Win32::UI::WindowsAndMessaging::DestroyWindow;
    unsafe {
        let _ = DestroyWindow(HWND(hwnd_raw as *mut std::ffi::c_void));
    }
}

/// Native Windows folder picker (`IFileOpenDialog` with `FOS_PICKFOLDERS`).
/// Returns `Ok(None)` if the user cancelled.
#[cfg(target_os = "windows")]
pub fn pick_folder_dialog() -> Result<Option<PathBuf>, CoreError> {
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
        CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::Shell::{
        FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH,
    };

    unsafe {
        let hr = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let should_uninit = hr.is_ok();
        let res = (|| -> Result<Option<PathBuf>, CoreError> {
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)
                    .map_err(|e| CoreError::Io(format!("FileOpenDialog init failed: {e}")))?;
            let opts = dialog
                .GetOptions()
                .map_err(|e| CoreError::Io(e.to_string()))?;
            dialog
                .SetOptions(opts | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)
                .map_err(|e| CoreError::Io(e.to_string()))?;

            match dialog.Show(None) {
                Ok(()) => {
                    let item = dialog
                        .GetResult()
                        .map_err(|e| CoreError::Io(e.to_string()))?;
                    let display = item
                        .GetDisplayName(SIGDN_FILESYSPATH)
                        .map_err(|e| CoreError::Io(e.to_string()))?;
                    let path_str = display
                        .to_string()
                        .map_err(|e| CoreError::Io(e.to_string()))?;
                    CoTaskMemFree(Some(display.0 as *const std::ffi::c_void));
                    Ok(Some(PathBuf::from(path_str)))
                }
                Err(_) => Ok(None),
            }
        })();
        if should_uninit {
            CoUninitialize();
        }
        res
    }
}

#[cfg(not(target_os = "windows"))]
pub fn pick_folder_dialog() -> Result<Option<PathBuf>, CoreError> {
    Ok(None)
}

pub struct DesktopHost {
    paths: PlatformPaths,
    secrets: Arc<dyn SecretStore>,
    media: Arc<dyn MediaSessionBridge>,
}

impl DesktopHost {
    pub fn new(
        data_dir_override: Option<PathBuf>,
        cache_dir_override: Option<PathBuf>,
        db_path_override: Option<PathBuf>,
    ) -> Self {
        let base_data = data_dir_override.unwrap_or_else(|| {
            dirs::data_local_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("Aether")
        });
        let base_cache = cache_dir_override.unwrap_or_else(|| {
            dirs::cache_dir()
                .unwrap_or_else(std::env::temp_dir)
                .join("Aether")
        });
        let temp_dir = base_cache.join("tmp");

        Self {
            paths: PlatformPaths {
                data_dir: base_data,
                cache_dir: base_cache,
                temp_dir,
                db_path_override,
            },
            secrets: Arc::new(InMemorySecretStore::default()),
            media: Arc::new(DesktopMediaSession::start()),
        }
    }
}

impl PlatformHost for DesktopHost {
    fn paths(&self) -> PlatformPaths {
        self.paths.clone()
    }

    fn secrets(&self) -> Arc<dyn SecretStore> {
        Arc::clone(&self.secrets)
    }

    fn media_session(&self) -> Arc<dyn MediaSessionBridge> {
        Arc::clone(&self.media)
    }

    fn open_url(&self, url: &str) -> Result<(), CoreError> {
        #[cfg(target_os = "windows")]
        {
            std::process::Command::new("cmd")
                .args(["/C", "start", "", url])
                .spawn()
                .map_err(|e| CoreError::Io(e.to_string()))?;
            Ok(())
        }
        #[cfg(target_os = "macos")]
        {
            std::process::Command::new("open")
                .arg(url)
                .spawn()
                .map_err(|e| CoreError::Io(e.to_string()))?;
            Ok(())
        }
        #[cfg(all(not(target_os = "windows"), not(target_os = "macos")))]
        {
            std::process::Command::new("xdg-open")
                .arg(url)
                .spawn()
                .map_err(|e| CoreError::Io(e.to_string()))?;
            Ok(())
        }
    }

    fn open_platform_media(&self, r: &PlatformMediaRef) -> Result<Box<dyn MediaSource>, CoreError> {
        Err(CoreError::Unsupported(format!(
            "platform media URI not used on desktop: {}",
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
