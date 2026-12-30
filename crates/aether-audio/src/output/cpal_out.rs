use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use aether_domain::DeviceId;
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream, StreamConfig};
use rtrb::Consumer;

use crate::command::StreamFormat;
use crate::error::{AudioError, AudioResult};
use crate::output::AudioOutput;
use crate::ring::drain_rt_callback;
use crate::shared::RtShared;

pub struct CpalOutput {
    device_id: Option<DeviceId>,
    stream: Option<Stream>,
    device_lost: Arc<AtomicBool>,
}

impl CpalOutput {
    pub fn new(device_id: Option<DeviceId>, device_lost: Arc<AtomicBool>) -> Self {
        Self {
            device_id,
            stream: None,
            device_lost,
        }
    }

    pub fn set_device_id(&mut self, id: Option<DeviceId>) {
        self.device_id = id;
    }

    fn select_device(&self) -> AudioResult<cpal::Device> {
        let host = cpal::default_host();
        if let Some(ref target) = self.device_id
            && let Ok(mut devices) = host.output_devices()
            && let Some(found) = devices
                .find(|d| d.id().ok().map(|i| i.to_string()).as_deref() == Some(target.0.as_str()))
        {
            return Ok(found);
        }
        host.default_output_device()
            .ok_or_else(|| AudioError::Output("no default audio output device".to_string()))
    }
}

impl AudioOutput for CpalOutput {
    fn start(
        &mut self,
        mut consumer: Consumer<f32>,
        shared: Arc<RtShared>,
    ) -> AudioResult<StreamFormat> {
        self.stop();
        self.device_lost.store(false, Ordering::Release);

        let device = self.select_device()?;
        let default_cfg = device
            .default_output_config()
            .map_err(|e| AudioError::Output(format!("default_output_config: {e}")))?;

        let sample_rate = default_cfg.sample_rate();
        let channels = default_cfg.channels();
        let sample_format = default_cfg.sample_format();
        let config: StreamConfig = default_cfg.into();
        shared
            .output_sample_rate
            .store(sample_rate, Ordering::Release);

        let lost_flag = Arc::clone(&self.device_lost);
        let err_fn = move |err: cpal::Error| {
            tracing::warn!(?err, "cpal output stream error (device lost)");
            lost_flag.store(true, Ordering::Release);
        };

        let ch_usize = usize::from(channels);
        let stream = match sample_format {
            SampleFormat::F32 => device.build_output_stream(
                config,
                move |data: &mut [f32], _| {
                    drain_rt_callback(&mut consumer, &shared, data, ch_usize);
                },
                err_fn,
                None,
            ),
            SampleFormat::I16 => {
                let mut scratch = vec![0.0f32; 4096 * ch_usize.max(2)];
                device.build_output_stream(
                    config,
                    move |data: &mut [i16], _| {
                        let n = data.len().min(scratch.len());
                        drain_rt_callback(&mut consumer, &shared, &mut scratch[..n], ch_usize);
                        for (dst, &s) in data[..n].iter_mut().zip(&scratch[..n]) {
                            *dst = (s.clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        }
                        if n < data.len() {
                            data[n..].fill(0);
                        }
                    },
                    err_fn,
                    None,
                )
            }
            SampleFormat::U16 => {
                let mut scratch = vec![0.0f32; 4096 * ch_usize.max(2)];
                device.build_output_stream(
                    config,
                    move |data: &mut [u16], _| {
                        let n = data.len().min(scratch.len());
                        drain_rt_callback(&mut consumer, &shared, &mut scratch[..n], ch_usize);
                        for (dst, &s) in data[..n].iter_mut().zip(&scratch[..n]) {
                            *dst = ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16;
                        }
                        if n < data.len() {
                            data[n..].fill(u16::MAX / 2);
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => {
                return Err(AudioError::Output(format!(
                    "unsupported output sample format: {other:?}"
                )));
            }
        }
        .map_err(|e| AudioError::Output(format!("build_output_stream: {e}")))?;

        stream
            .play()
            .map_err(|e| AudioError::Output(format!("stream.play: {e}")))?;

        self.stream = Some(stream);
        Ok(StreamFormat {
            sample_rate,
            channels,
        })
    }

    fn stop(&mut self) {
        self.stream = None;
    }
}
