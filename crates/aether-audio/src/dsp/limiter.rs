use aether_domain::LimiterMode;

use crate::dsp::meter::{db_to_linear, linear_to_db};

/// Ceiling at -1.0 dBTP (~0.89125 linear) to prevent inter-sample digital clipping.
const CEILING_LINEAR: f32 = 0.891_250_9;

pub struct Limiter {
    sample_rate: f32,
    gain: f32,
    last_gr_db: f32,
}

impl Limiter {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000) as f32,
            gain: 1.0,
            last_gr_db: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate.max(8000) as f32;
    }

    pub fn reset(&mut self) {
        self.gain = 1.0;
        self.last_gr_db = 0.0;
    }

    pub fn last_gain_reduction_db(&self) -> f32 {
        self.last_gr_db
    }

    /// Processes stereo audio in-place; when `mode == Off` (or `Auto` with no positive gain boost
    /// and no samples exceeding the ceiling), leaves samples bit-for-bit untouched.
    pub fn process(
        &mut self,
        stereo: &mut [f32],
        mode: LimiterMode,
        has_positive_boost: bool,
    ) -> f32 {
        match mode {
            LimiterMode::Off => {
                self.gain = 1.0;
                self.last_gr_db = 0.0;
                return 0.0;
            }
            LimiterMode::Auto if !has_positive_boost => {
                // Fast check: if already at unity and no sample exceeds 1.0, preserve bit-exact output.
                if (self.gain - 1.0).abs() < 1e-6 && !stereo.iter().any(|s| s.abs() > 1.0) {
                    self.last_gr_db = 0.0;
                    return 0.0;
                }
            }
            _ => {}
        }

        let release_coeff = (-1.0 / (0.060 * self.sample_rate)).exp(); // 60 ms release
        let ceiling = if mode == LimiterMode::Auto && !has_positive_boost {
            db_to_linear(-0.1)
        } else {
            CEILING_LINEAR
        };

        let mut max_gr_db = 0.0f32;
        for frame in stereo.as_chunks_mut::<2>().0 {
            let peak = frame[0].abs().max(frame[1].abs());
            let target_gain = if peak > ceiling { ceiling / peak } else { 1.0 };

            if target_gain < self.gain {
                // Instant attack to prevent clipping.
                self.gain = target_gain;
            } else {
                self.gain = release_coeff * self.gain + (1.0 - release_coeff) * target_gain;
                if (1.0 - self.gain).abs() < 1e-5 {
                    self.gain = 1.0;
                }
            }

            let gr_db = (-linear_to_db(self.gain)).max(0.0);
            if gr_db > max_gr_db {
                max_gr_db = gr_db;
            }

            frame[0] *= self.gain;
            frame[1] *= self.gain;
        }
        self.last_gr_db = max_gr_db;
        max_gr_db
    }
}
