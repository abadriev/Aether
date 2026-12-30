use rubato::audioadapter_buffers::direct::InterleavedSlice;
use rubato::{Async, FixedAsync, Indexing, PolynomialDegree, Resampler};

use crate::command::ResampleQuality;
use crate::error::{AudioError, AudioResult};

const RESAMPLE_CHUNK_FRAMES: usize = 512;

/// Stereo interleaved resampler backed by `rubato 5.2`.
/// Performs an exact zero-copy pass-through when `ratio == 1.0`.
pub struct StereoResampler {
    ratio: f64,
    quality: ResampleQuality,
    inner: Option<Async<f32>>,
    in_fifo: Vec<f32>,
    out_scratch: Vec<f32>,
}

impl StereoResampler {
    pub fn new(src_rate: u32, dst_rate: u32, quality: ResampleQuality) -> AudioResult<Self> {
        let ratio = f64::from(dst_rate.max(8000)) / f64::from(src_rate.max(8000));
        Self::with_ratio(ratio, quality)
    }

    pub fn with_ratio(ratio: f64, quality: ResampleQuality) -> AudioResult<Self> {
        let ratio = ratio.clamp(0.25, 4.0);
        let mut s = Self {
            ratio,
            quality,
            inner: None,
            in_fifo: Vec::with_capacity(RESAMPLE_CHUNK_FRAMES * 4),
            out_scratch: Vec::new(),
        };
        s.rebuild()?;
        Ok(s)
    }

    pub fn set_ratio(&mut self, ratio: f64) -> AudioResult<()> {
        let ratio = ratio.clamp(0.25, 4.0);
        if (self.ratio - ratio).abs() < 1e-6 {
            return Ok(());
        }
        self.ratio = ratio;
        self.in_fifo.clear();
        self.rebuild()
    }

    pub fn is_bypass(&self) -> bool {
        self.inner.is_none()
    }

    pub fn reset(&mut self) {
        self.in_fifo.clear();
        if let Some(ref mut r) = self.inner {
            r.reset();
        }
    }

    fn rebuild(&mut self) -> AudioResult<()> {
        if (self.ratio - 1.0).abs() < 1e-6 {
            self.inner = None;
            self.out_scratch.clear();
            return Ok(());
        }
        let deg = match self.quality {
            ResampleQuality::High => PolynomialDegree::Cubic,
            ResampleQuality::Fast => PolynomialDegree::Linear,
        };
        let resampler = Async::<f32>::new_poly(
            self.ratio,
            2.0,
            deg,
            RESAMPLE_CHUNK_FRAMES,
            2,
            FixedAsync::Input,
        )
        .map_err(|e| AudioError::Dsp(format!("rubato init failed: {e}")))?;
        let out_max = resampler.output_frames_max();
        self.out_scratch.resize(out_max * 2, 0.0);
        self.inner = Some(resampler);
        Ok(())
    }

    /// Resamples interleaved stereo `input` and appends resulting stereo frames to `out`.
    pub fn process(&mut self, input: &[f32], out: &mut Vec<f32>) -> AudioResult<()> {
        let Some(ref mut resampler) = self.inner else {
            out.extend_from_slice(input);
            return Ok(());
        };

        self.in_fifo.extend_from_slice(input);
        let needed_frames = resampler.input_frames_next();
        let needed_samples = needed_frames * 2;
        let out_max_frames = resampler.output_frames_max();
        if self.out_scratch.len() < out_max_frames * 2 {
            self.out_scratch.resize(out_max_frames * 2, 0.0);
        }

        let mut consumed_samples = 0usize;
        while self.in_fifo.len() - consumed_samples >= needed_samples {
            let chunk = &self.in_fifo[consumed_samples..consumed_samples + needed_samples];
            let in_adapter = InterleavedSlice::new(chunk, 2, needed_frames)
                .map_err(|e| AudioError::Dsp(format!("resample in adapter: {e}")))?;
            let mut out_adapter = InterleavedSlice::new_mut(
                &mut self.out_scratch[..out_max_frames * 2],
                2,
                out_max_frames,
            )
            .map_err(|e| AudioError::Dsp(format!("resample out adapter: {e}")))?;

            let (_in_used, out_written) = resampler
                .process_into_buffer(&in_adapter, &mut out_adapter, None)
                .map_err(|e| AudioError::Dsp(format!("resample process: {e}")))?;
            out.extend_from_slice(&self.out_scratch[..out_written * 2]);
            consumed_samples += needed_samples;
        }

        if consumed_samples > 0 {
            self.in_fifo.drain(..consumed_samples);
        }
        Ok(())
    }

    /// Flushes remaining buffered frames at end-of-stream.
    pub fn flush(&mut self, out: &mut Vec<f32>) -> AudioResult<()> {
        let Some(ref mut resampler) = self.inner else {
            return Ok(());
        };
        let rem_frames = self.in_fifo.len() / 2;
        if rem_frames == 0 {
            return Ok(());
        }
        let needed_frames = resampler.input_frames_next();
        self.in_fifo.resize(needed_frames * 2, 0.0);
        let out_max_frames = resampler.output_frames_max();
        if self.out_scratch.len() < out_max_frames * 2 {
            self.out_scratch.resize(out_max_frames * 2, 0.0);
        }
        let in_adapter =
            InterleavedSlice::new(&self.in_fifo[..needed_frames * 2], 2, needed_frames)
                .map_err(|e| AudioError::Dsp(format!("resample flush in: {e}")))?;
        let mut out_adapter = InterleavedSlice::new_mut(
            &mut self.out_scratch[..out_max_frames * 2],
            2,
            out_max_frames,
        )
        .map_err(|e| AudioError::Dsp(format!("resample flush out: {e}")))?;
        let indexing = Indexing {
            input_offset: 0,
            output_offset: 0,
            partial_len: Some(rem_frames),
            active_channels_mask: None,
        };
        let (_in_used, out_written) = resampler
            .process_into_buffer(&in_adapter, &mut out_adapter, Some(&indexing))
            .map_err(|e| AudioError::Dsp(format!("resample flush: {e}")))?;
        let expected_out = ((rem_frames as f64) * self.ratio).round() as usize;
        let emit = out_written.min(expected_out);
        out.extend_from_slice(&self.out_scratch[..emit * 2]);
        self.in_fifo.clear();
        Ok(())
    }
}
