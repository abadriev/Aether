#[derive(Debug, Clone, Copy, Default)]
pub struct MeterReading {
    pub peak_l_db: f32,
    pub peak_r_db: f32,
    pub gain_reduction_db: f32,
}

pub struct PeakMeter {
    peak_l: f32,
    peak_r: f32,
    max_gr_db: f32,
}

impl Default for PeakMeter {
    fn default() -> Self {
        Self::new()
    }
}

impl PeakMeter {
    pub fn new() -> Self {
        Self {
            peak_l: 0.0,
            peak_r: 0.0,
            max_gr_db: 0.0,
        }
    }

    pub fn observe(&mut self, stereo: &[f32], gain_reduction_db: f32) {
        for frame in stereo.as_chunks::<2>().0 {
            let al = frame[0].abs();
            let ar = frame[1].abs();
            if al > self.peak_l {
                self.peak_l = al;
            }
            if ar > self.peak_r {
                self.peak_r = ar;
            }
        }
        if gain_reduction_db > self.max_gr_db {
            self.max_gr_db = gain_reduction_db;
        }
    }

    pub fn take_reading(&mut self) -> MeterReading {
        let r = MeterReading {
            peak_l_db: linear_to_db(self.peak_l),
            peak_r_db: linear_to_db(self.peak_r),
            gain_reduction_db: self.max_gr_db,
        };
        self.peak_l = 0.0;
        self.peak_r = 0.0;
        self.max_gr_db = 0.0;
        r
    }
}

pub fn linear_to_db(v: f32) -> f32 {
    if v <= 1e-6 { -120.0 } else { 20.0 * v.log10() }
}

pub fn db_to_linear(db: f32) -> f32 {
    10.0f32.powf(db / 20.0)
}
