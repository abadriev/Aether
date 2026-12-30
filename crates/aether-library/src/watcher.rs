use std::path::{Path, PathBuf};
use std::time::Duration;

use aether_domain::{RootId, is_supported_extension};
use crossbeam_channel::{Receiver, bounded};
use notify_debouncer_mini::notify::{RecommendedWatcher, RecursiveMode};
use notify_debouncer_mini::{DebounceEventResult, DebouncedEventBatch, Debouncer, new_debouncer};

#[derive(Debug, Clone)]
pub struct WatchEvent {
    pub root_id: RootId,
    pub paths: Vec<PathBuf>,
    pub rescan_all: bool,
}

/// Filesystem watcher with a 2-second debounce window.
/// Drops cleanly via RAII, stopping all OS watch handles.
pub struct LibraryWatcher {
    debouncer: Debouncer<RecommendedWatcher>,
    rx: Receiver<WatchEvent>,
    roots: Vec<(RootId, PathBuf)>,
}

impl LibraryWatcher {
    pub fn start(roots: Vec<(RootId, PathBuf)>) -> Result<Self, String> {
        let (tx, rx) = bounded::<WatchEvent>(64);
        let roots_for_cb = roots.clone();

        let mut debouncer =
            new_debouncer(Duration::from_secs(2), move |res: DebounceEventResult| {
                let Ok(batch) = res else {
                    return;
                };
                match batch {
                    DebouncedEventBatch::Events(events) => {
                        let mut grouped: Vec<(RootId, Vec<PathBuf>)> = Vec::new();
                        for ev in events {
                            if !is_relevant_path(&ev.path) {
                                continue;
                            }
                            if let Some((rid, _)) = roots_for_cb
                                .iter()
                                .find(|(_, root_dir)| ev.path.starts_with(root_dir))
                            {
                                if let Some((_, list)) =
                                    grouped.iter_mut().find(|(id, _)| id == rid)
                                {
                                    list.push(ev.path);
                                } else {
                                    grouped.push((*rid, vec![ev.path]));
                                }
                            }
                        }
                        for (root_id, paths) in grouped {
                            let _ = tx.try_send(WatchEvent {
                                root_id,
                                paths,
                                rescan_all: false,
                            });
                        }
                    }
                    DebouncedEventBatch::Rescan => {
                        for &(root_id, _) in &roots_for_cb {
                            let _ = tx.try_send(WatchEvent {
                                root_id,
                                paths: Vec::new(),
                                rescan_all: true,
                            });
                        }
                    }
                    _ => {}
                }
            })
            .map_err(|e| format!("failed to start watcher: {e}"))?;

        for (_, dir) in &roots {
            if dir.exists() {
                debouncer
                    .watcher()
                    .watch(dir, RecursiveMode::Recursive)
                    .map_err(|e| format!("failed to watch {}: {e}", dir.display()))?;
            }
        }

        Ok(Self {
            debouncer,
            rx,
            roots,
        })
    }

    pub fn add_root(&mut self, root_id: RootId, dir: PathBuf) -> Result<(), String> {
        if dir.exists() {
            self.debouncer
                .watcher()
                .watch(&dir, RecursiveMode::Recursive)
                .map_err(|e| format!("failed to watch {}: {e}", dir.display()))?;
        }
        self.roots.push((root_id, dir));
        Ok(())
    }

    pub fn receiver(&self) -> &Receiver<WatchEvent> {
        &self.rx
    }
}

fn is_relevant_path(path: &Path) -> bool {
    if path.is_dir() {
        return true;
    }
    match path.extension().and_then(|e| e.to_str()) {
        Some(ext) => is_supported_extension(ext),
        None => true,
    }
}
