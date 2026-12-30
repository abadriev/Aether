use aether_domain::{DspParams, LimiterMode};

use crate::command::ResampleQuality;
use crate::dsp::delay::StereoDelay;
use crate::dsp::dynamics::Compressor;
use crate::dsp::eq::ParametricEq;
use crate::dsp::gain::GainStage;
use crate::dsp::limiter::Limiter;
use crate::dsp::meter::{MeterReading, PeakMeter};
use crate::dsp::resample::StereoResampler;
use crate::dsp::reverb::StereoReverb;
use crate::dsp::stereo::StereoStage;
use crate::dsp::stretch::TimePitchProcessor;
use crate::error::AudioResult;

const EQ_BLOCK_FRAMES: usize = 64;

/// Full Sound Lab DSP chain executing on the decoder thread (Section 7.3):
/// `Time/Pitch -> EQ -> Compressor -> Delay -> Reverb -> Stereo -> Gain/ReplayGain -> Limiter -> Device Resampler`.
///
/// Guarantees bit-for-bit pass-through when all parameters are neutral and `src_rate == dst_rate`.
pub struct FxChain {
    src_rate: u32,
    dst_rate: u32,
    params: DspParams,
    stretch: TimePitchProcessor,
    eq: ParametricEq,
    compressor: Compressor,
    delay: StereoDelay,
    reverb: StereoReverb,
    stereo: StereoStage,
    gain: GainStage,
    limiter: Limiter,
    resampler: StereoResampler,
    meter: PeakMeter,
    work_buf: Vec<f32>,
}

impl FxChain {
    pub fn new(src_rate: u32, dst_rate: u32, quality: ResampleQuality) -> AudioResult<Self> {
        let sr = src_rate.max(8000);
        let dr = dst_rate.max(8000);
        Ok(Self {
            src_rate: sr,
            dst_rate: dr,
            params: DspParams::default(),
            stretch: TimePitchProcessor::new(sr),
            eq: ParametricEq::new(sr),
            compressor: Compressor::new(sr),
            delay: StereoDelay::new(sr),
            reverb: StereoReverb::new(sr),
            stereo: StereoStage::new(),
            gain: GainStage::new(sr),
            limiter: Limiter::new(sr),
            resampler: StereoResampler::new(sr, dr, quality)?,
            meter: PeakMeter::new(),
            work_buf: Vec::with_capacity(8192),
        })
    }

    pub fn set_rates(&mut self, src_rate: u32, dst_rate: u32) -> AudioResult<()> {
        let sr = src_rate.max(8000);
        let dr = dst_rate.max(8000);
        if self.src_rate != sr {
            self.src_rate = sr;
            self.stretch.set_sample_rate(sr)?;
            self.eq.set_sample_rate(sr);
            self.compressor.set_sample_rate(sr);
            self.delay.set_sample_rate(sr);
            self.reverb.set_sample_rate(sr);
            self.gain.set_sample_rate(sr);
            self.limiter.set_sample_rate(sr);
        }
        if self.dst_rate != dr || self.resampler.is_bypass() != (sr == dr) {
            self.dst_rate = dr;
            let ratio = f64::from(dr) / f64::from(sr);
            self.resampler.set_ratio(ratio)?;
        }
        Ok(())
    }

    pub fn apply_params(&mut self, params: DspParams, snap_smoothers: bool) -> AudioResult<()> {
        self.params = params;
        self.stretch
            .reconfigure(params.speed, params.pitch_cents, params.speed_mode)?;
        self.eq.apply(params.fx.eq);
        self.compressor.set_params(params.fx.compressor);
        self.delay.set_params(params.fx.delay);
        self.reverb.set_params(params.fx.reverb);
        self.stereo.set_params(params.fx.stereo);
        self.gain.set_gain_db(params.gain_db, params.replaygain_db);
        if snap_smoothers {
            self.gain.snap();
        }
        Ok(())
    }

    pub fn params(&self) -> &DspParams {
        &self.params
    }

    pub fn latency_source_frames(&self) -> usize {
        self.stretch.latency_frames()
    }

    pub fn reset_state(&mut self) {
        self.stretch.reset();
        self.eq.reset();
        self.compressor.reset();
        self.delay.reset();
        self.reverb.reset();
        self.limiter.reset();
        self.resampler.reset();
        self.work_buf.clear();
    }

    /// True when every DSP block is off/neutral and sample rates match -> exact bit-for-bit passthrough.
    pub fn is_bit_exact_neutral(&self) -> bool {
        self.stretch.is_bypass()
            && !self.eq.is_active()
            && self.params.fx.compressor.is_none()
            && self.params.fx.delay.is_none()
            && self.params.fx.reverb.is_none()
            && self.stereo.is_neutral()
            && self.gain.is_bypass()
            && !self.has_positive_boost()
            && self.params.fx.limiter != LimiterMode::On
            && self.resampler.is_bypass()
    }

    fn has_positive_boost(&self) -> bool {
        let eq_boost = self.params.fx.eq.is_some_and(|e| {
            e.preamp_db > 0.0 || e.bands.iter().any(|b| b.enabled && b.gain_db > 0.0)
        });
        let comp_boost = self.params.fx.compressor.is_some_and(|c| c.makeup_db > 0.0);
        (self.params.gain_db + self.params.replaygain_db) > 0.0 || eq_boost || comp_boost
    }

    /// Processes interleaved stereo `input` and appends output frames to `out`.
    pub fn process(
        &mut self,
        input: &[f32],
        out: &mut Vec<f32>,
        collect_meter: bool,
    ) -> AudioResult<()> {
        if input.is_empty() {
            return Ok(());
        }

        // Strict bit-for-bit fast path when all Sound Lab parameters are neutral.
        if self.is_bit_exact_neutral() {
            if collect_meter {
                self.meter.observe(input, 0.0);
            }
            out.extend_from_slice(input);
            return Ok(());
        }

        self.work_buf.clear();
        self.stretch.process(input, &mut self.work_buf)?;
        self.process_fx_inplace(collect_meter);
        self.resampler.process(&self.work_buf, out)?;
        Ok(())
    }

    /// Flushes stretcher & resampler tails at end-of-stream.
    pub fn flush(&mut self, out: &mut Vec<f32>, collect_meter: bool) -> AudioResult<()> {
        if self.is_bit_exact_neutral() {
            return Ok(());
        }
        self.work_buf.clear();
        self.stretch.flush(&mut self.work_buf)?;
        if !self.work_buf.is_empty() {
            self.process_fx_inplace(collect_meter);
            self.resampler.process(&self.work_buf, out)?;
        }
        self.resampler.flush(out)?;
        Ok(())
    }

    pub fn take_meter(&mut self) -> MeterReading {
        self.meter.take_reading()
    }

    fn process_fx_inplace(&mut self, collect_meter: bool) {
        let has_boost = self.has_positive_boost();
        let lim_mode = self.params.fx.limiter;
        let block_samples = EQ_BLOCK_FRAMES * 2;
        let mut max_gr_db = 0.0f32;

        for chunk in self.work_buf.chunks_mut(block_samples) {
            self.eq.process(chunk);
            let comp_gr = self.compressor.process(chunk);
            self.delay.process(chunk);
            self.reverb.process(chunk);
            self.stereo.process(chunk);
            self.gain.process(chunk);
            let lim_gr = self.limiter.process(chunk, lim_mode, has_boost);
            max_gr_db = max_gr_db.max(comp_gr).max(lim_gr);
        }

        if collect_meter {
            self.meter.observe(&self.work_buf, max_gr_db);
        }
    }
}
