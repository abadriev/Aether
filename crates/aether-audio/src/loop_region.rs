use aether_domain::LoopRegion;

use crate::dsp::fade::crossfade_splice;

const MIN_LOOP_MS: u64 = 100;
const SPLICE_CROSSFADE_MS: u64 = 5;

/// Manages A-B loop boundaries in source-sample coordinates with a smooth 5 ms splice crossfade.
pub struct LoopController {
    region: Option<LoopRegion>,
    sample_rate: u32,
    pending_outgoing: Vec<f32>,
}

impl LoopController {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            region: None,
            sample_rate: sample_rate.max(8000),
            pending_outgoing: Vec::new(),
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate.max(8000);
        self.pending_outgoing.clear();
    }

    pub fn set_region(&mut self, region: Option<LoopRegion>) {
        self.region = region.filter(|r| r.b_ms >= r.a_ms.saturating_add(MIN_LOOP_MS));
        self.pending_outgoing.clear();
    }

    pub fn region(&self) -> Option<LoopRegion> {
        self.region
    }

    pub fn crossfade_frames(&self) -> usize {
        ((u64::from(self.sample_rate) * SPLICE_CROSSFADE_MS) / 1000).max(16) as usize
    }

    /// Processes a freshly decoded source-timeline chunk starting at `chunk_start_frame`.
    ///
    /// - If a previous wrap saved an outgoing crossfade tail, blends it smoothly into the start of `samples`.
    /// - If `samples` reaches or crosses `b_frame`, trims `samples` at `b_frame`, stores the final
    ///   5 ms tail for blending into the wrapped A-point, and returns `Some(a_ms)` so the pipeline seeks to `A`.
    pub fn apply(&mut self, chunk_start_frame: u64, samples: &mut Vec<f32>) -> Option<u64> {
        if !self.pending_outgoing.is_empty() && !samples.is_empty() {
            let xfade_samples = self.pending_outgoing.len().min(samples.len());
            crossfade_splice(
                &self.pending_outgoing[..xfade_samples],
                &mut samples[..xfade_samples],
            );
            if xfade_samples >= self.pending_outgoing.len() {
                self.pending_outgoing.clear();
            } else {
                self.pending_outgoing.drain(..xfade_samples);
            }
        }

        let region = self.region?;
        let sr = u64::from(self.sample_rate);
        let b_frame = (region.b_ms * sr) / 1000;
        let chunk_frames = (samples.len() / 2) as u64;
        let chunk_end_frame = chunk_start_frame + chunk_frames;

        if chunk_end_frame < b_frame {
            return None;
        }

        let keep_frames = b_frame.saturating_sub(chunk_start_frame) as usize;
        let keep_samples = (keep_frames * 2).min(samples.len());

        // Capture last 5 ms before `B` to crossfade into `A` without a click.
        let xfade_samples = (self.crossfade_frames() * 2).min(keep_samples);
        if xfade_samples > 0 {
            self.pending_outgoing.clear();
            self.pending_outgoing
                .extend_from_slice(&samples[keep_samples - xfade_samples..keep_samples]);
            // Trim the overlap tail from the pre-wrap buffer so `outgoing` blends cleanly into `A`.
            samples.truncate(keep_samples - xfade_samples);
        } else {
            samples.truncate(keep_samples);
        }

        Some(region.a_ms)
    }

    pub fn clear_pending(&mut self) {
        self.pending_outgoing.clear();
    }
}
