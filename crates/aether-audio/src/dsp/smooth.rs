/// One-pole exponential smoother (~20 ms default) to eliminate zipper noise on live parameter updates.
#[derive(Debug, Clone, Copy)]
pub struct Smoother {
    current: f32,
    target: f32,
    coeff: f32,
}

impl Smoother {
    pub fn new(initial: f32, sample_rate: u32, time_ms: f32) -> Self {
        let coeff = compute_coeff(sample_rate, time_ms);
        Self {
            current: initial,
            target: initial,
            coeff,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32, time_ms: f32) {
        self.coeff = compute_coeff(sample_rate, time_ms);
    }

    pub fn set_target(&mut self, target: f32) {
        self.target = target;
    }

    pub fn reset(&mut self, value: f32) {
        self.current = value;
        self.target = value;
    }

    pub fn current(&self) -> f32 {
        self.current
    }

    #[inline(always)]
    pub fn advance(&mut self) -> f32 {
        let diff = self.target - self.current;
        if diff.abs() < 1e-6 {
            self.current = self.target;
        } else {
            self.current += diff * self.coeff;
        }
        self.current
    }
}

fn compute_coeff(sample_rate: u32, time_ms: f32) -> f32 {
    let samples = (sample_rate.max(8000) as f32) * (time_ms.max(0.1) * 0.001);
    1.0 - (-1.0 / samples).exp()
}
