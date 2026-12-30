use aether_domain::{EqBand, EqParams, FilterKind};
use biquad::{Biquad, Coefficients, DirectForm2Transposed, ToHertz, Type};

use crate::dsp::meter::db_to_linear;

/// 10-band parametric equalizer backed by `biquad` (RBJ Audio EQ Cookbook).
/// Coefficients are recomputed at block boundaries (64 frames), never per sample, with zero allocations.
pub struct ParametricEq {
    sample_rate: u32,
    enabled: bool,
    preamp_lin: f32,
    band_enabled: [bool; 10],
    left: [DirectForm2Transposed<f32>; 10],
    right: [DirectForm2Transposed<f32>; 10],
    last_params: Option<EqParams>,
}

impl ParametricEq {
    pub fn new(sample_rate: u32) -> Self {
        let bypass = passthrough_coeffs();
        Self {
            sample_rate: sample_rate.max(8000),
            enabled: false,
            preamp_lin: 1.0,
            band_enabled: [false; 10],
            left: std::array::from_fn(|_| DirectForm2Transposed::<f32>::new(bypass)),
            right: std::array::from_fn(|_| DirectForm2Transposed::<f32>::new(bypass)),
            last_params: None,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8000);
        if self.sample_rate != sr {
            self.sample_rate = sr;
            let prev = self.last_params;
            self.last_params = None;
            self.apply(prev);
        }
    }

    pub fn reset(&mut self) {
        for f in &mut self.left {
            f.reset_state();
        }
        for f in &mut self.right {
            f.reset_state();
        }
    }

    pub fn apply(&mut self, params: Option<EqParams>) {
        if self.last_params == params {
            return;
        }
        self.last_params = params;

        let Some(p) = params else {
            self.enabled = false;
            self.preamp_lin = 1.0;
            self.band_enabled = [false; 10];
            return;
        };

        self.enabled = true;
        self.preamp_lin = db_to_linear(p.preamp_db.clamp(-12.0, 6.0));
        let nyquist = (self.sample_rate as f32) * 0.45;

        for (i, band) in p.bands.iter().enumerate() {
            if !band.enabled || is_flat_band(band) {
                self.band_enabled[i] = false;
                continue;
            }
            if let Some(coeffs) = build_coeffs(band, self.sample_rate as f32, nyquist) {
                self.left[i].update_coefficients(coeffs);
                self.right[i].update_coefficients(coeffs);
                self.band_enabled[i] = true;
            } else {
                self.band_enabled[i] = false;
            }
        }
    }

    pub fn is_active(&self) -> bool {
        self.enabled
    }

    pub fn process(&mut self, stereo: &mut [f32]) {
        if !self.enabled {
            return;
        }
        let preamp = self.preamp_lin;
        let has_preamp = (preamp - 1.0).abs() > 1e-6;

        for frame in stereo.as_chunks_mut::<2>().0 {
            let mut l = if has_preamp {
                frame[0] * preamp
            } else {
                frame[0]
            };
            let mut r = if has_preamp {
                frame[1] * preamp
            } else {
                frame[1]
            };

            for i in 0..10 {
                if self.band_enabled[i] {
                    l = self.left[i].run(l);
                    r = self.right[i].run(r);
                }
            }
            frame[0] = l;
            frame[1] = r;
        }
    }
}

fn is_flat_band(b: &EqBand) -> bool {
    matches!(
        b.kind,
        FilterKind::Peaking | FilterKind::LowShelf | FilterKind::HighShelf
    ) && b.gain_db.abs() < 1e-4
}

fn build_coeffs(band: &EqBand, sr: f32, nyquist: f32) -> Option<Coefficients<f32>> {
    let f0 = band.freq_hz.clamp(20.0, nyquist);
    let q = band.q.clamp(0.3, 8.0);
    let gain = band.gain_db.clamp(-12.0, 12.0);
    let ty = match band.kind {
        FilterKind::Peaking => Type::PeakingEQ(gain),
        FilterKind::LowShelf => Type::LowShelf(gain),
        FilterKind::HighShelf => Type::HighShelf(gain),
        FilterKind::LowPass => Type::LowPass,
        FilterKind::HighPass => Type::HighPass,
    };
    Coefficients::<f32>::from_params(ty, sr.hz(), f0.hz(), q).ok()
}

fn passthrough_coeffs() -> Coefficients<f32> {
    Coefficients {
        a1: 0.0,
        a2: 0.0,
        b0: 1.0,
        b1: 0.0,
        b2: 0.0,
    }
}
