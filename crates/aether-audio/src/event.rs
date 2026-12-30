use std::time::Instant;

use aether_domain::SessionId;

use crate::command::StreamFormat;
use crate::error::AudioError;
use crate::stats::EngineStats;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineState {
    Idle,
    Loading,
    Playing,
    Paused,
    Stopped,
}

#[derive(Debug, Clone)]
pub enum EngineEvent {
    State {
        session: Option<SessionId>,
        state: EngineState,
    },
    Started {
        session: SessionId,
        duration_ms: Option<u64>,
        format: StreamFormat,
    },
    Position {
        session: SessionId,
        ms: u64,
        at: Instant,
    },
    Transitioned {
        from: SessionId,
        to: SessionId,
    },
    Ended {
        session: SessionId,
    },
    Buffering {
        session: SessionId,
        on: bool,
    },
    Error {
        session: Option<SessionId>,
        error: AudioError,
    },
    DeviceLost,
    DevicesChanged,
    Stats(EngineStats),
    Levels {
        peak_l_db: f32,
        peak_r_db: f32,
        gain_reduction_db: f32,
    },
    LoopWrapped {
        session: SessionId,
    },
}
