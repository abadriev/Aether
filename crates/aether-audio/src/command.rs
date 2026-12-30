use aether_domain::{DeviceId, DspParams, LoopRegion, SessionId};

use crate::source::SourceSpec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StreamFormat {
    pub sample_rate: u32,
    pub channels: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ResampleQuality {
    #[default]
    High,
    Fast,
}

#[derive(Debug, Clone)]
pub struct EngineConfig {
    pub ring_ms: u32,
    pub device: Option<DeviceId>,
    pub resample: ResampleQuality,
}

impl Default for EngineConfig {
    fn default() -> Self {
        Self {
            ring_ms: 300,
            device: None,
            resample: ResampleQuality::High,
        }
    }
}

#[derive(Debug)]
pub enum EngineCommand {
    Load {
        session: SessionId,
        source: SourceSpec,
        start_ms: u64,
        autoplay: bool,
        gain_db: f32,
    },
    Preload {
        session: SessionId,
        source: SourceSpec,
        gain_db: f32,
    },
    CancelPreload,
    Play,
    Pause,
    Stop,
    Seek {
        ms: u64,
    },
    SetVolume(f32),
    SetDevice(Option<DeviceId>),
    SetDsp(Box<DspParams>),
    SetLoop(Option<LoopRegion>),
    SetResponsive(bool),
}
