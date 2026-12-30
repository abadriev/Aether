use aether_domain::SpeedMode;
use signalsmith_stretch::Stretch;

use crate::command::ResampleQuality;
use crate::dsp::resample::StereoResampler;
use crate::error::AudioResult;

const STRETCH_BLOCK_FRAMES: usize = 512;

/// Independent time-stretching and pitch-shifting (`signalsmith-stretch`, MIT, paired with
/// exact `rubato` resampling for sub-cent pitch accuracy) plus tape-style varispeed (`rubato`).
/// Performs bit-exact bypass when `speed == 1.0 && pitch == 0`.
pub struct TimePitchProcessor {
    sample_rate: u32,
    speed: f32,
    pitch_cents: i16,
    mode: SpeedMode,
    stretch: Option<Stretch>,
    /// Resampler used either for `SpeedMode::Varispeed` (ratio = `1 / speed`)
    /// or for exact pitch transposition in `SpeedMode::Independent` (ratio = `1 / pitch_ratio`).
    resampler: Option<StereoResampler>,
    in_fifo: Vec<f32>,
    out_scratch: Vec<f32>,
    stretch_buf: Vec<f32>,
    /// Fractional output frame accumulator keeps tempo duration error well below ±0.5%.
    frac_out_frames: f64,
    /// Number of initial latency frames to trim when starting a stretched stream.
    preroll_trim_frames: usize,
    total_latency_frames: usize,
}

impl TimePitchProcessor {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8000),
            speed: 1.0,
            pitch_cents: 0,
            mode: SpeedMode::Independent,
            stretch: None,
            resampler: None,
            in_fifo: Vec::with_capacity(STRETCH_BLOCK_FRAMES * 4),
            out_scratch: Vec::with_capacity(STRETCH_BLOCK_FRAMES * 6),
            stretch_buf: Vec::with_capacity(STRETCH_BLOCK_FRAMES * 6),
            frac_out_frames: 0.0,
            preroll_trim_frames: 0,
            total_latency_frames: 0,
        }
    }

    pub fn set_sample_rate(&mut self, sample_rate: u32) -> AudioResult<()> {
        let sr = sample_rate.max(8000);
        if self.sample_rate != sr {
            self.sample_rate = sr;
            self.stretch = None;
            self.resampler = None;
            self.in_fifo.clear();
            self.reconfigure(self.speed, self.pitch_cents, self.mode)?;
        }
        Ok(())
    }

    pub fn is_bypass(&self) -> bool {
        (self.speed - 1.0).abs() < 1e-4 && self.pitch_cents == 0
    }

    pub fn latency_frames(&self) -> usize {
        if self.is_bypass() {
            0
        } else {
            self.total_latency_frames
        }
    }

    pub fn reset(&mut self) {
        self.in_fifo.clear();
        self.stretch_buf.clear();
        self.frac_out_frames = 0.0;
        if let Some(ref mut s) = self.stretch {
            s.reset();
            self.preroll_trim_frames = s.input_latency() + s.output_latency();
        }
        if let Some(ref mut r) = self.resampler {
            r.reset();
        }
    }

    /// Output-to-input time-stretch ratio fed to `signalsmith-stretch` in `Independent` mode.
    /// Combined with `resampler` (`1 / pitch_ratio`), net duration is `1 / speed` and net pitch is `pitch_ratio`.
    fn independent_stretch_ratio(&self) -> f64 {
        let pitch_ratio = 2.0f64.powf(f64::from(self.pitch_cents) / 1200.0);
        pitch_ratio / f64::from(self.speed)
    }

    pub fn reconfigure(
        &mut self,
        speed: f32,
        pitch_cents: i16,
        mode: SpeedMode,
    ) -> AudioResult<()> {
        let speed = speed.clamp(0.5, 2.0);
        let pitch_cents = pitch_cents.clamp(-1200, 1200);
        let mode_changed = self.mode != mode;
        self.speed = speed;
        self.pitch_cents = pitch_cents;
        self.mode = mode;

        if self.is_bypass() {
            self.in_fifo.clear();
            self.stretch_buf.clear();
            self.frac_out_frames = 0.0;
            self.total_latency_frames = 0;
            return Ok(());
        }

        match mode {
            SpeedMode::Independent => {
                let pitch_ratio = 2.0f64.powf(f64::from(pitch_cents) / 1200.0);
                let stretch_ratio = pitch_ratio / f64::from(speed);
                let need_stretch = (stretch_ratio - 1.0).abs() > 1e-5;

                if need_stretch {
                    let stretch = self
                        .stretch
                        .get_or_insert_with(|| Stretch::preset_default(2, self.sample_rate));
                    // Always keep spectral transposition at 0 semitones: pure phase-locked
                    // time-stretching + rubato resampling preserves exact pitch (< 0.1 cent).
                    stretch.set_transpose_factor(1.0, None);
                    if mode_changed || self.total_latency_frames == 0 {
                        stretch.reset();
                        self.in_fifo.clear();
                        self.frac_out_frames = 0.0;
                        self.preroll_trim_frames =
                            stretch.input_latency() + stretch.output_latency();
                    }
                    self.total_latency_frames = stretch.input_latency() + stretch.output_latency();
                } else {
                    self.in_fifo.clear();
                    self.frac_out_frames = 0.0;
                    self.total_latency_frames = 0;
                }

                if pitch_cents != 0 {
                    let resample_ratio = 1.0 / pitch_ratio;
                    if let Some(ref mut r) = self.resampler {
                        r.set_ratio(resample_ratio)?;
                    } else {
                        self.resampler = Some(StereoResampler::with_ratio(
                            resample_ratio,
                            ResampleQuality::High,
                        )?);
                    }
                } else {
                    self.resampler = None;
                }
            }
            SpeedMode::Varispeed => {
                // Varispeed: tape-like ratio = 1 / speed (faster speed -> fewer output frames, higher pitch).
                let ratio = 1.0 / f64::from(speed);
                if let Some(ref mut r) = self.resampler {
                    r.set_ratio(ratio)?;
                } else {
                    self.resampler =
                        Some(StereoResampler::with_ratio(ratio, ResampleQuality::High)?);
                }
                self.total_latency_frames = 0;
            }
        }
        Ok(())
    }

    /// Processes interleaved stereo input frames and appends stretched/shifted stereo frames to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> AudioResult<()> {
        if self.is_bypass() {
            out.extend_from_slice(input);
            return Ok(());
        }

        match self.mode {
            SpeedMode::Varispeed => {
                if let Some(ref mut r) = self.resampler {
                    r.process(input, out)?;
                } else {
                    out.extend_from_slice(input);
                }
                Ok(())
            }
            SpeedMode::Independent => {
                let stretch_ratio = self.independent_stretch_ratio();
                let need_stretch = (stretch_ratio - 1.0).abs() > 1e-5;

                if !need_stretch {
                    if let Some(ref mut r) = self.resampler {
                        r.process(input, out)?;
                    } else {
                        out.extend_from_slice(input);
                    }
                    return Ok(());
                }

                let Some(ref mut stretch) = self.stretch else {
                    out.extend_from_slice(input);
                    return Ok(());
                };

                self.in_fifo.extend_from_slice(input);
                let block_samples = STRETCH_BLOCK_FRAMES * 2;
                let mut offset = 0usize;
                self.stretch_buf.clear();

                while self.in_fifo.len() - offset >= block_samples {
                    let exact_out =
                        (STRETCH_BLOCK_FRAMES as f64) * stretch_ratio + self.frac_out_frames;
                    let out_frames = exact_out.floor().max(1.0) as usize;
                    self.frac_out_frames = exact_out - (out_frames as f64);

                    let out_samples = out_frames * 2;
                    if self.out_scratch.len() < out_samples {
                        self.out_scratch.resize(out_samples, 0.0);
                    }
                    stretch.process(
                        &self.in_fifo[offset..offset + block_samples],
                        &mut self.out_scratch[..out_samples],
                    );
                    append_with_trim(
                        &self.out_scratch[..out_samples],
                        &mut self.preroll_trim_frames,
                        &mut self.stretch_buf,
                    );
                    offset += block_samples;
                }
                if offset > 0 {
                    self.in_fifo.drain(..offset);
                }

                if !self.stretch_buf.is_empty() {
                    if let Some(ref mut r) = self.resampler {
                        r.process(&self.stretch_buf, out)?;
                    } else {
                        out.extend_from_slice(&self.stretch_buf);
                    }
                }
                Ok(())
            }
        }
    }

    /// Flushes remaining buffered samples and stretcher/resampler latency tails at end-of-stream.
    pub fn flush(&mut self, out: &mut Vec<f32>) -> AudioResult<()> {
        if self.is_bypass() {
            return Ok(());
        }
        match self.mode {
            SpeedMode::Varispeed => {
                if let Some(ref mut r) = self.resampler {
                    r.flush(out)?;
                }
                Ok(())
            }
            SpeedMode::Independent => {
                let stretch_ratio = self.independent_stretch_ratio();
                let need_stretch = (stretch_ratio - 1.0).abs() > 1e-5;
                self.stretch_buf.clear();

                if need_stretch && let Some(ref mut stretch) = self.stretch {
                    let rem_frames = self.in_fifo.len() / 2;
                    if rem_frames > 0 {
                        let exact_out = (rem_frames as f64) * stretch_ratio + self.frac_out_frames;
                        let out_frames = exact_out.round().max(1.0) as usize;
                        self.frac_out_frames = 0.0;
                        let out_samples = out_frames * 2;
                        if self.out_scratch.len() < out_samples {
                            self.out_scratch.resize(out_samples, 0.0);
                        }
                        stretch.process(
                            &self.in_fifo[..rem_frames * 2],
                            &mut self.out_scratch[..out_samples],
                        );
                        append_with_trim(
                            &self.out_scratch[..out_samples],
                            &mut self.preroll_trim_frames,
                            &mut self.stretch_buf,
                        );
                        self.in_fifo.clear();
                    }

                    // Drain the stretcher's internal latency tail so total duration matches `input * stretch_ratio`.
                    let latency_in = stretch.input_latency();
                    let latency_out = stretch.output_latency();
                    let tail_frames =
                        ((latency_in as f64) * stretch_ratio).round() as usize + latency_out;
                    if tail_frames > 0 {
                        let zeros = vec![0.0f32; latency_in.max(1) * 2];
                        let out_samples = tail_frames * 2;
                        if self.out_scratch.len() < out_samples {
                            self.out_scratch.resize(out_samples, 0.0);
                        }
                        stretch.process(&zeros, &mut self.out_scratch[..out_samples]);
                        append_with_trim(
                            &self.out_scratch[..out_samples],
                            &mut self.preroll_trim_frames,
                            &mut self.stretch_buf,
                        );
                    }
                }

                if let Some(ref mut r) = self.resampler {
                    if !self.stretch_buf.is_empty() {
                        r.process(&self.stretch_buf, out)?;
                    }
                    r.flush(out)?;
                } else {
                    out.extend_from_slice(&self.stretch_buf);
                }
                Ok(())
            }
        }
    }
}

fn append_with_trim(samples: &[f32], trim_frames: &mut usize, out: &mut Vec<f32>) {
    let frames = samples.len() / 2;
    if *trim_frames >= frames {
        *trim_frames -= frames;
        return;
    }
    let skip_samples = *trim_frames * 2;
    *trim_frames = 0;
    out.extend_from_slice(&samples[skip_samples..]);
}
