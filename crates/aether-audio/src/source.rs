use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use parking_lot::{Condvar, Mutex};

use crate::error::{AudioError, AudioResult};

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FormatHint {
    pub extension: Option<String>,
    pub mime: Option<String>,
}

/// Platform-specific opaque handle for Android SAF (`content://`) or iOS security-scoped bookmarks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlatformMediaRef {
    pub uri: String,
    pub hint: FormatHint,
}

/// Shared progress cell updated by `DownloadManager` while writing a `.part` file.
/// Allows `GrowingFileSource` to block the decoder thread (never the RT callback) until bytes arrive.
pub struct DownloadProgressCell {
    bytes_written: AtomicU64,
    total_bytes: AtomicU64,
    finished: AtomicBool,
    failed: AtomicBool,
    cancelled: AtomicBool,
    lock: Mutex<()>,
    cv: Condvar,
}

impl DownloadProgressCell {
    pub fn new(total_bytes: Option<u64>) -> Self {
        Self {
            bytes_written: AtomicU64::new(0),
            total_bytes: AtomicU64::new(total_bytes.unwrap_or(0)),
            finished: AtomicBool::new(false),
            failed: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
            lock: Mutex::new(()),
            cv: Condvar::new(),
        }
    }

    pub fn set_bytes_written(&self, n: u64) {
        self.bytes_written.store(n, Ordering::Release);
        let _g = self.lock.lock();
        self.cv.notify_all();
    }

    pub fn mark_finished(&self) {
        self.finished.store(true, Ordering::Release);
        let _g = self.lock.lock();
        self.cv.notify_all();
    }

    pub fn mark_failed(&self) {
        self.failed.store(true, Ordering::Release);
        let _g = self.lock.lock();
        self.cv.notify_all();
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Release);
        let _g = self.lock.lock();
        self.cv.notify_all();
    }

    pub fn total_bytes(&self) -> Option<u64> {
        let t = self.total_bytes.load(Ordering::Acquire);
        (t > 0).then_some(t)
    }

    fn wait_for_offset(&self, needed_offset: u64) -> io::Result<()> {
        let mut guard = self.lock.lock();
        while self.bytes_written.load(Ordering::Acquire) < needed_offset {
            if self.finished.load(Ordering::Acquire) {
                return Ok(());
            }
            if self.cancelled.load(Ordering::Acquire) {
                return Err(io::Error::new(
                    io::ErrorKind::Interrupted,
                    "download cancelled",
                ));
            }
            if self.failed.load(Ordering::Acquire) {
                return Err(io::Error::new(io::ErrorKind::BrokenPipe, "download failed"));
            }
            self.cv.wait(&mut guard);
        }
        Ok(())
    }
}

pub trait MediaSource: Read + Seek + Send + Sync + 'static {
    fn byte_len(&self) -> Option<u64>;
    fn is_seekable(&self) -> bool;
    fn hint(&self) -> FormatHint;
}

#[derive(Clone)]
pub enum SourceSpec {
    File(PathBuf),
    Growing {
        path: PathBuf,
        progress: Arc<DownloadProgressCell>,
    },
    Platform(PlatformMediaRef),
    Stems {
        files: [PathBuf; 4],
    },
}

impl std::fmt::Debug for SourceSpec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::File(p) => f.debug_tuple("File").field(p).finish(),
            Self::Growing { path, .. } => f.debug_struct("Growing").field("path", path).finish(),
            Self::Platform(r) => f.debug_tuple("Platform").field(r).finish(),
            Self::Stems { files } => f.debug_struct("Stems").field("files", files).finish(),
        }
    }
}

pub trait SourceOpener: Send + Sync {
    fn open(&self, spec: &SourceSpec) -> AudioResult<Box<dyn MediaSource>>;
}

pub struct FileMediaSource {
    file: File,
    len: Option<u64>,
    hint: FormatHint,
}

impl FileMediaSource {
    pub fn open(path: &PathBuf) -> AudioResult<Self> {
        let file =
            File::open(path).map_err(|e| AudioError::Io(format!("{}: {e}", path.display())))?;
        let len = file.metadata().ok().map(|m| m.len());
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        Ok(Self {
            file,
            len,
            hint: FormatHint {
                extension,
                mime: None,
            },
        })
    }
}

impl Read for FileMediaSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.file.read(buf)
    }
}

impl Seek for FileMediaSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.file.seek(pos)
    }
}

impl MediaSource for FileMediaSource {
    fn byte_len(&self) -> Option<u64> {
        self.len
    }
    fn is_seekable(&self) -> bool {
        true
    }
    fn hint(&self) -> FormatHint {
        self.hint.clone()
    }
}

pub struct GrowingFileSource {
    file: File,
    pos: u64,
    progress: Arc<DownloadProgressCell>,
    hint: FormatHint,
}

impl GrowingFileSource {
    pub fn open(path: &PathBuf, progress: Arc<DownloadProgressCell>) -> AudioResult<Self> {
        let file =
            File::open(path).map_err(|e| AudioError::Io(format!("{}: {e}", path.display())))?;
        let extension = path
            .extension()
            .and_then(|e| e.to_str())
            .map(str::to_ascii_lowercase);
        Ok(Self {
            file,
            pos: 0,
            progress,
            hint: FormatHint {
                extension,
                mime: None,
            },
        })
    }
}

impl Read for GrowingFileSource {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        if buf.is_empty() {
            return Ok(0);
        }
        loop {
            let n = self.file.read(buf)?;
            if n > 0 {
                self.pos += n as u64;
                return Ok(n);
            }
            if self.progress.finished.load(Ordering::Acquire) {
                return Ok(0);
            }
            self.progress.wait_for_offset(self.pos + 1)?;
        }
    }
}

impl Seek for GrowingFileSource {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        let target = match pos {
            SeekFrom::Start(o) => o,
            SeekFrom::Current(d) => self.pos.saturating_add_signed(d),
            SeekFrom::End(d) => {
                let len = self
                    .progress
                    .total_bytes()
                    .unwrap_or_else(|| self.progress.bytes_written.load(Ordering::Acquire));
                len.saturating_add_signed(d)
            }
        };
        self.progress.wait_for_offset(target)?;
        self.pos = self.file.seek(SeekFrom::Start(target))?;
        Ok(self.pos)
    }
}

impl MediaSource for GrowingFileSource {
    fn byte_len(&self) -> Option<u64> {
        self.progress.total_bytes()
    }
    fn is_seekable(&self) -> bool {
        true
    }
    fn hint(&self) -> FormatHint {
        self.hint.clone()
    }
}

/// Default local filesystem opener for desktop and CLI usage.
pub struct DefaultSourceOpener;

impl SourceOpener for DefaultSourceOpener {
    fn open(&self, spec: &SourceSpec) -> AudioResult<Box<dyn MediaSource>> {
        match spec {
            SourceSpec::File(path) => Ok(Box::new(FileMediaSource::open(path)?)),
            SourceSpec::Growing { path, progress } => Ok(Box::new(GrowingFileSource::open(
                path,
                Arc::clone(progress),
            )?)),
            SourceSpec::Platform(r) => Err(AudioError::Unsupported(format!(
                "platform media ref requires PlatformHost opener: {}",
                r.uri
            ))),
            SourceSpec::Stems { .. } => Err(AudioError::Unsupported(
                "stems playback is implemented in Stage 7".to_string(),
            )),
        }
    }
}
