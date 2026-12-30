use aether_domain::ReverbParams;

const MAX_PREDELAY_MS: u32 = 200;
// Classic Freeverb comb & allpass tunings at 44.1 kHz (scaled for actual sample rate).
const COMB_TUNINGS_44K: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
const ALLPASS_TUNINGS_44K: [usize; 4] = [556, 441, 341, 225];
const STEREO_SPREAD_44K: usize = 23;

struct Comb {
    buf: Vec<f32>,
    idx: usize,
    filter_store: f32,
}

impl Comb {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
            filter_store: 0.0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
        self.filter_store = 0.0;
    }

    #[inline(always)]
    fn process(&mut self, input: f32, feedback: f32, damp1: f32, damp2: f32) -> f32 {
        let output = self.buf[self.idx];
        self.filter_store = output * damp2 + self.filter_store * damp1;
        self.buf[self.idx] = input + self.filter_store * feedback;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

struct AllPass {
    buf: Vec<f32>,
    idx: usize,
}

impl AllPass {
    fn new(len: usize) -> Self {
        Self {
            buf: vec![0.0; len.max(1)],
            idx: 0,
        }
    }

    fn reset(&mut self) {
        self.buf.fill(0.0);
        self.idx = 0;
    }

    #[inline(always)]
    fn process(&mut self, input: f32) -> f32 {
        let buf_out = self.buf[self.idx];
        let output = -input + buf_out;
        self.buf[self.idx] = input + buf_out * 0.5;
        self.idx += 1;
        if self.idx >= self.buf.len() {
            self.idx = 0;
        }
        output
    }
}

/// Freeverb-style stereo algorithmic reverb with pre-delay (up to 200 ms).
/// All comb, allpass, and predelay buffers are pre-allocated on sample-rate setup (zero runtime allocs).
pub struct StereoReverb {
    sample_rate: u32,
    predelay_l: Vec<f32>,
    predelay_r: Vec<f32>,
    predelay_pos: usize,
    combs_l: Vec<Comb>,
    combs_r: Vec<Comb>,
    allpass_l: Vec<AllPass>,
    allpass_r: Vec<AllPass>,
    params: Option<ReverbParams>,
}

impl StereoReverb {
    pub fn new(sample_rate: u32) -> Self {
        let mut r = Self {
            sample_rate: 0,
            predelay_l: Vec::new(),
            predelay_r: Vec::new(),
            predelay_pos: 0,
            combs_l: Vec::new(),
            combs_r: Vec::new(),
            allpass_l: Vec::new(),
            allpass_r: Vec::new(),
            params: None,
        };
        r.set_sample_rate(sample_rate.max(8000));
        r
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) {
        let sr = sample_rate.max(8000);
        if self.sample_rate == sr {
            return;
        }
        self.sample_rate = sr;
        let scale = sr as f64 / 44_100.0;
        let spread = ((STEREO_SPREAD_44K as f64) * scale).round().max(1.0) as usize;

        let pd_cap = ((u64::from(sr) * u64::from(MAX_PREDELAY_MS)) / 1000) as usize + 4;
        self.predelay_l = vec![0.0; pd_cap];
        self.predelay_r = vec![0.0; pd_cap];
        self.predelay_pos = 0;

        self.combs_l = COMB_TUNINGS_44K
            .iter()
            .map(|&n| Comb::new(((n as f64) * scale).round() as usize))
            .collect();
        self.combs_r = COMB_TUNINGS_44K
            .iter()
            .map(|&n| Comb::new(((n as f64) * scale).round() as usize + spread))
            .collect();
        self.allpass_l = ALLPASS_TUNINGS_44K
            .iter()
            .map(|&n| AllPass::new(((n as f64) * scale).round() as usize))
            .collect();
        self.allpass_r = ALLPASS_TUNINGS_44K
            .iter()
            .map(|&n| AllPass::new(((n as f64) * scale).round() as usize + spread))
            .collect();
    }

    pub fn reset(&mut self) {
        self.predelay_l.fill(0.0);
        self.predelay_r.fill(0.0);
        self.predelay_pos = 0;
        for c in &mut self.combs_l {
            c.reset();
        }
        for c in &mut self.combs_r {
            c.reset();
        }
        for a in &mut self.allpass_l {
            a.reset();
        }
        for a in &mut self.allpass_r {
            a.reset();
        }
    }

    pub fn set_params(&mut self, params: Option<ReverbParams>) {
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
        let room = p.room_size.clamp(0.0, 1.0);
        let decay = p.decay.clamp(0.0, 1.0);
        // Map room + decay into stable Freeverb feedback [0.70 .. 0.96].
        let feedback = 0.70 + (0.5 * room + 0.5 * decay) * 0.26;
        let damp1 = p.damping.clamp(0.0, 1.0) * 0.55;
        let damp2 = 1.0 - damp1;
        let width = p.width.clamp(0.0, 1.0);
        let wet1 = mix * (width * 0.5 + 0.5);
        let wet2 = mix * ((1.0 - width) * 0.5);

        let pd_cap = self.predelay_l.len();
        let pd_samples =
            ((p.predelay_ms.clamp(0.0, MAX_PREDELAY_MS as f32) * self.sample_rate as f32) * 0.001)
                .round() as usize;
        let pd_samples = pd_samples.min(pd_cap.saturating_sub(1));

        for frame in stereo.as_chunks_mut::<2>().0 {
            let in_l = frame[0];
            let in_r = frame[1];

            let (pd_l, pd_r) = if pd_samples > 0 {
                let read_idx = (self.predelay_pos + pd_cap - pd_samples) % pd_cap;
                let pl = self.predelay_l[read_idx];
                let pr = self.predelay_r[read_idx];
                self.predelay_l[self.predelay_pos] = in_l;
                self.predelay_r[self.predelay_pos] = in_r;
                self.predelay_pos = (self.predelay_pos + 1) % pd_cap;
                (pl, pr)
            } else {
                (in_l, in_r)
            };

            let mono_in = (pd_l + pd_r) * 0.015;
            let mut out_l = 0.0f32;
            let mut out_r = 0.0f32;

            for c in &mut self.combs_l {
                out_l += c.process(mono_in, feedback, damp1, damp2);
            }
            for c in &mut self.combs_r {
                out_r += c.process(mono_in, feedback, damp1, damp2);
            }
            for a in &mut self.allpass_l {
                out_l = a.process(out_l);
            }
            for a in &mut self.allpass_r {
                out_r = a.process(out_r);
            }

            frame[0] = in_l * dry + out_l * wet1 + out_r * wet2;
            frame[1] = in_r * dry + out_r * wet1 + out_l * wet2;
        }
    }
}
