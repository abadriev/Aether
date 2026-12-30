use opus2::{Channels, Decoder};

use crate::error::{AudioError, AudioResult};

/// Maximum Opus frame size per channel (120 ms at 48 kHz = 5760 frames).
const MAX_OPUS_FRAME_SAMPLES: usize = 5760;

/// Opus packet decoder backed by `libopus` (`opus2`) for both Ogg Opus and WebM/Matroska Opus streams.
pub struct OpusPacketDecoder {
    decoder: Decoder,
    channels: usize,
    pre_skip_remaining: usize,
    pcm_scratch: Vec<f32>,
}

impl OpusPacketDecoder {
    pub fn new(channels: usize, extra_data: Option<&[u8]>) -> AudioResult<Self> {
        let opus_ch = if channels <= 1 {
            Channels::Mono
        } else {
            Channels::Stereo
        };
        let decoder = Decoder::new(48_000, opus_ch)
            .map_err(|e| AudioError::Decode(format!("opus decoder init failed: {e}")))?;

        // Parse OpusHead pre-skip (bytes 10..12 little-endian) when present.
        let pre_skip = extra_data
            .and_then(|d| {
                if d.len() >= 12 && &d[0..8] == b"OpusHead" {
                    Some(u16::from_le_bytes([d[10], d[11]]) as usize)
                } else {
                    None
                }
            })
            .unwrap_or(0);

        let actual_ch = if opus_ch == Channels::Mono { 1 } else { 2 };
        Ok(Self {
            decoder,
            channels: actual_ch,
            pre_skip_remaining: pre_skip,
            pcm_scratch: vec![0.0; MAX_OPUS_FRAME_SAMPLES * actual_ch],
        })
    }

    pub fn reset(&mut self) {
        let _ = self.decoder.reset_state();
        self.pre_skip_remaining = 0;
    }

    /// Decodes one Opus packet and appends interleaved stereo (`2 ch`) `f32` samples to `out`.
    /// Returns the number of stereo frames appended.
    pub fn decode_packet(&mut self, data: &[u8], out: &mut Vec<f32>) -> AudioResult<usize> {
        if data.is_empty() {
            return Ok(0);
        }
        let frames = self
            .decoder
            .decode_float(data, &mut self.pcm_scratch, false)
            .map_err(|e| AudioError::Decode(format!("opus decode failed: {e}")))?;

        let skip = self.pre_skip_remaining.min(frames);
        self.pre_skip_remaining -= skip;
        let valid_frames = frames - skip;
        if valid_frames == 0 {
            return Ok(0);
        }

        if self.channels == 2 {
            let start = skip * 2;
            let end = frames * 2;
            out.extend_from_slice(&self.pcm_scratch[start..end]);
        } else {
            out.reserve(valid_frames * 2);
            for &s in &self.pcm_scratch[skip..frames] {
                out.push(s);
                out.push(s);
            }
        }
        Ok(valid_frames)
    }
}
