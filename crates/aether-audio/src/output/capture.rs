use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use parking_lot::Mutex;
use rtrb::Consumer;

use crate::command::StreamFormat;
use crate::error::{AudioError, AudioResult};
use crate::output::AudioOutput;
use crate::ring::drain_rt_callback;
use crate::shared::RtShared;

/// Deterministic offline output sink that drains the ring buffer into a `Vec<f32>` without
/// requiring audio hardware. Used for gapless, seek, DSP neutral/response, and loop tests.
pub struct CaptureOutput {
    sample_rate: u32,
    channels: u16,
    captured: Arc<Mutex<Vec<f32>>>,
    stop_flag: Arc<AtomicBool>,
    worker: Option<JoinHandle<()>>,
    /// If true, discards captured samples (acts as `NullOutput` for 300-track soak tests).
    discard: bool,
}

impl CaptureOutput {
    pub fn new(sample_rate: u32, channels: u16) -> (Self, Arc<Mutex<Vec<f32>>>) {
        let captured = Arc::new(Mutex::new(Vec::new()));
        let out = Self {
            sample_rate,
            channels,
            captured: Arc::clone(&captured),
            stop_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            discard: false,
        };
        (out, captured)
    }

    pub fn null(sample_rate: u32, channels: u16) -> Self {
        Self {
            sample_rate,
            channels,
            captured: Arc::new(Mutex::new(Vec::new())),
            stop_flag: Arc::new(AtomicBool::new(false)),
            worker: None,
            discard: true,
        }
    }
}

impl AudioOutput for CaptureOutput {
    fn start(
        &mut self,
        mut consumer: Consumer<f32>,
        shared: Arc<RtShared>,
    ) -> AudioResult<StreamFormat> {
        self.stop();
        self.stop_flag.store(false, Ordering::Release);
        shared
            .output_sample_rate
            .store(self.sample_rate, Ordering::Release);

        let stop = Arc::clone(&self.stop_flag);
        let captured = Arc::clone(&self.captured);
        let discard = self.discard;
        let ch = usize::from(self.channels.max(1));

        let handle = thread::Builder::new()
            .name("aether-capture-out".to_string())
            .spawn(move || {
                let mut block = vec![0.0f32; 512 * ch];
                while !stop.load(Ordering::Acquire) {
                    if shared.flush_requested.load(Ordering::Acquire) {
                        drain_rt_callback(&mut consumer, &shared, &mut block, ch);
                        continue;
                    }
                    let playing = shared.playing.load(Ordering::Acquire);
                    let eof = shared.stream_eof.load(Ordering::Acquire);
                    let slots = consumer.slots();

                    if !playing && shared.fade_gain() <= 0.0 {
                        thread::sleep(Duration::from_millis(1));
                        continue;
                    }
                    if slots == 0 && !eof {
                        thread::sleep(Duration::from_micros(200));
                        continue;
                    }

                    // Drain available frames (never synthesize artificial underrun zeros unless EOF).
                    let frames_avail = (slots / 2).min(512);
                    if frames_avail > 0 {
                        let sample_count = frames_avail * ch;
                        drain_rt_callback(&mut consumer, &shared, &mut block[..sample_count], ch);
                        if !discard {
                            captured.lock().extend_from_slice(&block[..sample_count]);
                        }
                    } else if eof {
                        // One final drain call sets `playback_drained = true`.
                        let mut tail = [0.0f32; 2];
                        drain_rt_callback(&mut consumer, &shared, &mut tail, ch.min(2));
                        thread::sleep(Duration::from_millis(1));
                    }
                }
            })
            .map_err(|e| AudioError::Output(format!("spawn capture worker: {e}")))?;

        self.worker = Some(handle);
        Ok(StreamFormat {
            sample_rate: self.sample_rate,
            channels: self.channels,
        })
    }

    fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Release);
        if let Some(h) = self.worker.take() {
            let _ = h.join();
        }
    }
}

impl Drop for CaptureOutput {
    fn drop(&mut self) {
        self.stop();
    }
}
