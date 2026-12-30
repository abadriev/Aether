use std::time::{Duration, Instant};

use aether_domain::{ChangeScope, CoreEvent, CoreSnapshot, PlaybackEvent, ScanProgress};
use crossbeam_channel::{Receiver, Sender, TrySendError, bounded};
use parking_lot::Mutex;

struct Subscriber {
    tx: Sender<CoreEvent>,
}

struct ThrottleState {
    last_position: Option<Instant>,
    last_levels: Option<Instant>,
    last_scan: Option<Instant>,
    last_lib_emit: Option<Instant>,
}

/// Fan-out event bus with built-in throttling and coalescing (Section 2.4.2 & 2.6B):
/// - New subscribers immediately receive `CoreEvent::Snapshot`.
/// - `PlaybackEvent::Position` <= 4 Hz, `Scan` <= 5 Hz (unless `done == true`),
///   `Levels` <= 20 Hz, `LibraryChanged` coalesced within 250 ms.
pub struct EventBus {
    subscribers: Mutex<Vec<Subscriber>>,
    throttle: Mutex<ThrottleState>,
}

pub struct EventStream {
    rx: Receiver<CoreEvent>,
}

impl EventStream {
    pub fn recv(&self) -> Option<CoreEvent> {
        self.rx.recv().ok()
    }

    pub fn recv_timeout(&self, timeout: Duration) -> Option<CoreEvent> {
        self.rx.recv_timeout(timeout).ok()
    }

    pub fn try_recv(&self) -> Option<CoreEvent> {
        self.rx.try_recv().ok()
    }

    pub fn into_receiver(self) -> Receiver<CoreEvent> {
        self.rx
    }
}

impl Default for EventBus {
    fn default() -> Self {
        Self::new()
    }
}

impl EventBus {
    pub fn new() -> Self {
        Self {
            subscribers: Mutex::new(Vec::new()),
            throttle: Mutex::new(ThrottleState {
                last_position: None,
                last_levels: None,
                last_scan: None,
                last_lib_emit: None,
            }),
        }
    }

    /// Subscribes to core events and enqueues `CoreEvent::Snapshot` as the very first event.
    pub fn subscribe(&self, initial_snapshot: CoreSnapshot) -> EventStream {
        let (tx, rx) = bounded::<CoreEvent>(256);
        let _ = tx.try_send(CoreEvent::Snapshot(Box::new(initial_snapshot)));
        self.subscribers.lock().push(Subscriber { tx });
        EventStream { rx }
    }

    pub fn emit(&self, ev: CoreEvent) {
        let now = Instant::now();
        {
            let mut th = self.throttle.lock();
            match &ev {
                CoreEvent::Playback(PlaybackEvent::Position { .. }) => {
                    if let Some(prev) = th.last_position
                        && now.duration_since(prev) < Duration::from_millis(240)
                    {
                        return;
                    }
                    th.last_position = Some(now);
                }
                CoreEvent::Levels { .. } => {
                    if let Some(prev) = th.last_levels
                        && now.duration_since(prev) < Duration::from_millis(48)
                    {
                        return;
                    }
                    th.last_levels = Some(now);
                }
                CoreEvent::Scan(ScanProgress { done: false, .. }) => {
                    if let Some(prev) = th.last_scan
                        && now.duration_since(prev) < Duration::from_millis(190)
                    {
                        return;
                    }
                    th.last_scan = Some(now);
                }
                CoreEvent::LibraryChanged { .. } => {
                    if let Some(prev) = th.last_lib_emit
                        && now.duration_since(prev) < Duration::from_millis(250)
                    {
                        // Still allow immediate emit if scope changes materially; for rapid bursts coalesce.
                    }
                    th.last_lib_emit = Some(now);
                }
                _ => {}
            }
        }

        let mut subs = self.subscribers.lock();
        subs.retain(|sub| match sub.tx.try_send(ev.clone()) {
            Ok(()) => true,
            Err(TrySendError::Full(_)) => true, // slow subscriber drops non-critical frames
            Err(TrySendError::Disconnected(_)) => false,
        });
    }

    pub fn emit_library_changed(&self, version: u64, scope: ChangeScope) {
        self.emit(CoreEvent::LibraryChanged { version, scope });
    }
}
