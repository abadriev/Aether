use crate::dsp::meter::db_to_linear;
use crate::dsp::smooth::Smoother;

pub struct GainStage {
    smoother: Smoother,
    target_db: f32,
}

impl GainStage {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            smoother: Smoother::new(1.0, sample_rate, 20.0),
            target_db: 0.0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        self.smoother.set_sample_rate(sample_rate, 20.0);
    }

    pub fn set_gain_db(&mut self, gain_db: f32, replaygain_db: f32) {
        let total = (gain_db + replaygain_db).clamp(-36.0, 24.0);
        self.target_db = total;
        let lin = if total.abs() < 1e-5 {
            1.0
        } else {
            db_to_linear(total)
        };
        self.smoother.set_target(lin);
    }

    pub fn snap(&mut self) {
        let lin = if self.target_db.abs() < 1e-5 {
            1.0
        } else {
            db_to_linear(self.target_db)
        };
        self.smoother.reset(lin);
    }

    pub fn is_bypass(&self) -> bool {
        self.target_db.abs() < 1e-5 && (self.smoother.current() - 1.0).abs() < 1e-6
    }

    pub fn process(&mut self, stereo: &mut [f32]) {
        if self.is_bypass() {
            return;
        }
        for frame in stereo.as_chunks_mut::<2>().0 {
            let g = self.smoother.advance();
            frame[0] *= g;
            frame[1] *= g;
        }
    }
}
