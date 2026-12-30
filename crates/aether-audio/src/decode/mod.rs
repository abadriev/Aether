pub mod opus;
pub mod symphonia;

use crate::error::AudioResult;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DecodedInfo {
    pub sample_rate: u32,
    pub channels: u16,
    pub duration_ms: Option<u64>,
    pub total_frames: Option<u64>,
}

/// Unified streaming track decoder producing interleaved stereo (`2 ch`) `f32` PCM.
pub trait TrackDecoder: Send {
    fn info(&self) -> DecodedInfo;
    /// Decodes the next packet into `out` (appends interleaved stereo `f32` samples).
    /// Returns `Ok(0)` at end-of-stream.
    fn next_packet(&mut self, out: &mut Vec<f32>) -> AudioResult<usize>;
    /// Seeks to `ms` in source coordinates; returns actual landed position in milliseconds.
    fn seek_ms(&mut self, ms: u64) -> AudioResult<u64>;
    /// Current decoded cursor position in source milliseconds.
    fn position_ms(&self) -> u64;
}
