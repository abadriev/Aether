use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::UNIX_EPOCH;

use aether_domain::is_supported_extension;
use jwalk::{Parallelism, WalkDir};

#[derive(Debug, Clone)]
pub struct WalkedFile {
    pub abs_path: PathBuf,
    pub rel_path: String,
    pub size_bytes: u64,
    pub mtime_ns: i64,
}

/// Walks `root` using bounded parallelism (`threads`), filtering case-insensitively by supported
/// audio file extensions and honoring `cancel` promptly.
pub fn walk_root(
    root: &Path,
    threads: usize,
    cancel: &AtomicBool,
) -> Result<Vec<WalkedFile>, std::io::Error> {
    if !root.exists() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::NotFound,
            format!("library root does not exist: {}", root.display()),
        ));
    }

    let mut out = Vec::new();
    let walker = WalkDir::new(root)
        .follow_links(false)
        .skip_hidden(true)
        .parallelism(Parallelism::RayonNewPool(threads.max(1)));

    for entry_res in walker {
        if cancel.load(Ordering::Relaxed) {
            break;
        }
        let Ok(entry) = entry_res else {
            continue;
        };
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
            continue;
        };
        if !is_supported_extension(ext) {
            continue;
        }
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(rel) = path.strip_prefix(root) else {
            continue;
        };
        let rel_path = normalize_rel_path(rel);
        let mtime_ns = meta
            .modified()
            .ok()
            .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
            .map(|d| d.as_nanos().min(i64::MAX as u128) as i64)
            .unwrap_or(0);

        out.push(WalkedFile {
            abs_path: path,
            rel_path,
            size_bytes: meta.len(),
            mtime_ns,
        });
    }

    Ok(out)
}

pub fn normalize_rel_path(rel: &Path) -> String {
    rel.to_string_lossy().replace('\\', "/")
}
