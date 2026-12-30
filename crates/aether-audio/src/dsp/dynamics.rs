use aether_domain::CompressorParams;

use crate::dsp::meter::{db_to_linear, linear_to_db};

/// Stereo-linked feed-forward dynamic range compressor with dry/wet parallel mix.
pub struct Compressor {
    sample_rate: f32,
    params: Option<CompressorParams>,
    env_db: f32,
    last_gr_db: f32,
}

impl Compressor {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000) as f32,
            params: None,
            env_db: -120.0,
            last_gr_db: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.sample_rate = sample_rate.max(8000) as f32;
    }

    pub fn reset(&mut self) {
        self.env_db = -120.0;
        self.last_gr_db = 0.0;
    }

    pub fn set_params(&mut self, params: Option<CompressorParams>) {
        self.params = params;
        if params.is_none() {
            self.last_gr_db = 0.0;
        }
    }

    pub fn last_gain_reduction_db(&self) -> f32 {
        self.last_gr_db
    }

    pub fn process(&mut self, stereo: &mut [f32]) -> f32 {
        let Some(p) = self.params else {
            self.last_gr_db = 0.0;
            return 0.0;
        };

        let threshold = p.threshold_db.clamp(-60.0, 0.0);
        let ratio = p.ratio.clamp(1.0, 20.0);
        let attack_s = (p.attack_ms.clamp(0.1, 100.0)) * 0.001;
        let release_s = (p.release_ms.clamp(10.0, 1000.0)) * 0.001;
        let attack_c = (-1.0 / (attack_s * self.sample_rate)).exp();
        let release_c = (-1.0 / (release_s * self.sample_rate)).exp();
        let makeup = db_to_linear(p.makeup_db.clamp(-12.0, 24.0));
        let mix = p.mix.clamp(0.0, 1.0);
        let dry = 1.0 - mix;

        let mut max_gr = 0.0f32;
        for frame in stereo.as_chunks_mut::<2>().0 {
            let l = frame[0];
            let r = frame[1];
            let peak = l.abs().max(r.abs());
            let level_db = linear_to_db(peak);

            if level_db > self.env_db {
                self.env_db = attack_c * self.env_db + (1.0 - attack_c) * level_db;
            } else {
                self.env_db = release_c * self.env_db + (1.0 - release_c) * level_db;
            }

            let over_db = (self.env_db - threshold).max(0.0);
            let gr_db = over_db * (1.0 - 1.0 / ratio);
            if gr_db > max_gr {
                max_gr = gr_db;
            }
            let gain = db_to_linear(-gr_db) * makeup;

            frame[0] = l * dry + (l * gain) * mix;
            frame[1] = r * dry + (r * gain) * mix;
        }
        self.last_gr_db = max_gr;
        max_gr
    }
}
