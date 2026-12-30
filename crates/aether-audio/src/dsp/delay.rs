use aether_domain::DelayParams;

use crate::dsp::smooth::Smoother;

const MAX_DELAY_MS: u32 = 2000;

/// Stereo feedback delay with one-pole low-pass damping in the feedback loop.
/// Delay buffers are pre-allocated up to 2000 ms at session sample rate (zero runtime allocations).
pub struct StereoDelay {
    sample_rate: u32,
    buf_l: Vec<f32>,
    buf_r: Vec<f32>,
    write_pos: usize,
    lp_l: f32,
    lp_r: f32,
    time_smoother: Smoother,
    params: Option<DelayParams>,
}

impl StereoDelay {
    pub fn new(sample_rate: u32) -> Self {
        let sr = sample_rate.max(8000);
        let cap = ((u64::from(sr) * u64::from(MAX_DELAY_MS)) / 1000) as usize + 4;
        Self {
            sample_rate: sr,
            buf_l: vec![0.0; cap],
            buf_r: vec![0.0; cap],
            write_pos: 0,
            lp_l: 0.0,
            lp_r: 0.0,
            time_smoother: Smoother::new(250.0, sr, 20.0),
            params: None,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8000);
        if self.sample_rate != sr {
            self.sample_rate = sr;
            let cap = ((u64::from(sr) * u64::from(MAX_DELAY_MS)) / 1000) as usize + 4;
            self.buf_l.resize(cap, 0.0);
            self.buf_r.resize(cap, 0.0);
            self.reset();
            self.time_smoother.set_sample_rate(sr, 20.0);
        }
    }

    pub fn reset(&mut self) {
        self.buf_l.fill(0.0);
        self.buf_r.fill(0.0);
        self.write_pos = 0;
        self.lp_l = 0.0;
        self.lp_r = 0.0;
    }

    pub fn set_params(&mut self, params: Option<DelayParams>) {
        if let Some(p) = params {
            self.time_smoother
                .set_target(p.time_ms.clamp(1.0, MAX_DELAY_MS as f32));
        }
        self.params = params;
    }

    pub fn process(&mut self, stereo: &mut [f32]) {
        let Some(p) = self.params else {
            return;
        };
        let mix = p.mix.clamp(0.0, 1.0);
        if mix <= 1e-6 {
            return;
        }
        let dry = 1.0 - mix;
        let feedback = p.feedback.clamp(0.0, 0.90);
        let cutoff = p.damping_hz.clamp(200.0, (self.sample_rate as f32) * 0.45);
        let lp_alpha = 1.0 - (-2.0 * std::f32::consts::PI * cutoff / self.sample_rate as f32).exp();
        let cap = self.buf_l.len();
        let sr_ms = self.sample_rate as f32 * 0.001;

        for frame in stereo.as_chunks_mut::<2>().0 {
            let delay_samples = (self.time_smoother.advance() * sr_ms).clamp(1.0, (cap - 2) as f32);
            let d_floor = delay_samples.floor() as usize;
            let frac = delay_samples - d_floor as f32;

            let idx0 = (self.write_pos + cap - d_floor) % cap;
            let idx1 = (idx0 + cap - 1) % cap;

            let wet_l = self.buf_l[idx0] * (1.0 - frac) + self.buf_l[idx1] * frac;
            let wet_r = self.buf_r[idx0] * (1.0 - frac) + self.buf_r[idx1] * frac;

            self.lp_l += lp_alpha * (wet_l - self.lp_l);
            self.lp_r += lp_alpha * (wet_r - self.lp_r);

            let in_l = frame[0];
            let in_r = frame[1];
            self.buf_l[self.write_pos] = in_l + self.lp_l * feedback;
            self.buf_r[self.write_pos] = in_r + self.lp_r * feedback;
            self.write_pos = (self.write_pos + 1) % cap;

            frame[0] = in_l * dry + wet_l * mix;
            frame[1] = in_r * dry + wet_r * mix;
        }
    }
}
