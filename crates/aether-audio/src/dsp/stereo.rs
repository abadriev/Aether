use aether_domain::StereoParams;

pub struct StereoStage {
    params: StereoParams,
}

impl Default for StereoStage {
    fn default() -> Self {
        Self::new()
    }
}

impl StereoStage {
    pub fn new() -> Self {
        Self {
            params: StereoParams::default(),
        }
    }

    pub fn set_params(&mut self, params: StereoParams) {
        self.params = StereoParams {
            balance: params.balance.clamp(-1.0, 1.0),
            width: params.width.clamp(0.0, 2.0),
            mono: params.mono,
            swap_lr: params.swap_lr,
        };
    }

    pub fn is_neutral(&self) -> bool {
        !self.params.mono
            && !self.params.swap_lr
            && self.params.balance.abs() < 1e-6
            && (self.params.width - 1.0).abs() < 1e-6
    }

    pub fn process(&self, stereo: &mut [f32]) {
        if self.is_neutral() {
            return;
        }
        let p = self.params;
        let gain_l = if p.balance > 0.0 {
            1.0 - p.balance
        } else {
            1.0
        };
        let gain_r = if p.balance < 0.0 {
            1.0 + p.balance
        } else {
            1.0
        };

        for frame in stereo.as_chunks_mut::<2>().0 {
            let (mut l, mut r) = if p.swap_lr {
                (frame[1], frame[0])
            } else {
                (frame[0], frame[1])
            };

            if p.mono {
                let m = 0.5 * (l + r);
                l = m;
                r = m;
            } else if (p.width - 1.0).abs() >= 1e-6 {
                let mid = 0.5 * (l + r);
                let side = 0.5 * (l - r) * p.width;
                l = mid + side;
                r = mid - side;
            }

            frame[0] = l * gain_l;
            frame[1] = r * gain_r;
        }
    }
}
