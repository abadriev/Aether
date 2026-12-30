use serde::{Deserialize, Serialize};

use crate::{PresetId, TrackId};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SpeedMode {
    #[default]
    Independent = 0,
    Varispeed = 1,
}

impl SpeedMode {
    pub const fn as_i64(self) -> i64 {
        self as i64
    }

    pub const fn from_i64(v: i64) -> Option<Self> {
        match v {
            0 => Some(Self::Independent),
            1 => Some(Self::Varispeed),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FilterKind {
    #[default]
    Peaking,
    LowShelf,
    HighShelf,
    LowPass,
    HighPass,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqBand {
    pub enabled: bool,
    pub kind: FilterKind,
    pub freq_hz: f32,
    pub gain_db: f32,
    pub q: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct EqParams {
    pub preamp_db: f32,
    pub bands: [EqBand; 10],
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CompressorParams {
    pub threshold_db: f32,
    pub ratio: f32,
    pub attack_ms: f32,
    pub release_ms: f32,
    pub makeup_db: f32,
    pub mix: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DelayParams {
    pub time_ms: f32,
    pub feedback: f32,
    pub damping_hz: f32,
    pub mix: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ReverbParams {
    pub room_size: f32,
    pub decay: f32,
    pub predelay_ms: f32,
    pub damping: f32,
    pub width: f32,
    pub mix: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StereoParams {
    pub balance: f32,
    pub width: f32,
    pub mono: bool,
    pub swap_lr: bool,
}

impl Default for StereoParams {
    fn default() -> Self {
        Self {
            balance: 0.0,
            width: 1.0,
            mono: false,
            swap_lr: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LimiterMode {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct FxParams {
    pub version: u16,
    pub eq: Option<EqParams>,
    pub compressor: Option<CompressorParams>,
    pub delay: Option<DelayParams>,
    pub reverb: Option<ReverbParams>,
    pub stereo: StereoParams,
    pub limiter: LimiterMode,
}

impl Default for FxParams {
    fn default() -> Self {
        Self {
            version: 1,
            eq: None,
            compressor: None,
            delay: None,
            reverb: None,
            stereo: StereoParams::default(),
            limiter: LimiterMode::Auto,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StemMix {
    /// Gain multipliers for [vocals, drums, bass, other] in 0.0..=1.5.
    pub gain: [f32; 4],
    pub mute: [bool; 4],
    pub solo: [bool; 4],
}

impl Default for StemMix {
    fn default() -> Self {
        Self {
            gain: [1.0; 4],
            mute: [false; 4],
            solo: [false; 4],
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoopRegion {
    pub a_ms: u64,
    pub b_ms: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct DspParams {
    pub speed: f32,
    pub pitch_cents: i16,
    pub speed_mode: SpeedMode,
    pub gain_db: f32,
    pub replaygain_db: f32,
    pub fx: FxParams,
    pub stems: Option<StemMix>,
}

impl Default for DspParams {
    fn default() -> Self {
        Self {
            speed: 1.0,
            pitch_cents: 0,
            speed_mode: SpeedMode::Independent,
            gain_db: 0.0,
            replaygain_db: 0.0,
            fx: FxParams::default(),
            stems: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SoundScope {
    CurrentTrack,
    Global,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum FxSource {
    Global,
    Track,
    Preset(PresetId),
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum StemAvailability {
    None,
    Processing(f32),
    Ready,
    Unsupported,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SoundState {
    pub track: Option<TrackId>,
    pub effective: DspParams,
    pub fx_source: FxSource,
    pub loop_region: Option<LoopRegion>,
    pub stems_available: StemAvailability,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PresetRow {
    pub id: PresetId,
    pub name: String,
    pub builtin: bool,
    pub params: FxParams,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ExportFormat {
    #[default]
    Flac,
    Wav,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExportRequest {
    pub output_path: String,
    pub format: ExportFormat,
}
