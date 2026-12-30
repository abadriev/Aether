use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crossbeam_channel::{Sender, bounded};
use rtrb::RingBuffer;

use crate::command::{EngineCommand, EngineConfig};
use crate::error::{AudioError, AudioResult};
use crate::event::EngineEvent;
use crate::output::AudioOutput;
use crate::pipeline::{DecoderMsg, run_decoder_loop};
use crate::shared::RtShared;
use crate::source::SourceOpener;

enum ControlMsg {
    Cmd(EngineCommand),
    Shutdown,
}

/// Real-time audio engine facade.
///
/// Owns a controller thread (command coalescing, `AudioOutput` lifecycle, device recovery)
/// and a dedicated decoder/DSP thread connected to the RT callback exclusively via `rtrb` + atomics.
pub struct AudioEngine {
    cmd_tx: Sender<ControlMsg>,
    ctl_handle: Option<JoinHandle<()>>,
}

impl AudioEngine {
    pub fn spawn(
        cfg: EngineConfig,
        opener: Arc<dyn SourceOpener>,
        output: Box<dyn AudioOutput>,
        events: Sender<EngineEvent>,
    ) -> AudioResult<Self> {
        Self::spawn_with_device_lost(
            cfg,
            opener,
            output,
            Arc::new(AtomicBool::new(false)),
            events,
        )
    }

    pub fn spawn_with_device_lost(
        cfg: EngineConfig,
        opener: Arc<dyn SourceOpener>,
        mut output: Box<dyn AudioOutput>,
        device_lost: Arc<AtomicBool>,
        events: Sender<EngineEvent>,
    ) -> AudioResult<Self> {
        // Start output stream on the spawning call to confirm format & device availability,
        // then move ownership of `AudioOutput` into the controller thread for lifecycle & recovery.
        let initial_sr = 48_000u32;
        let ring_frames = ((u64::from(initial_sr) * u64::from(cfg.ring_ms.clamp(60, 1000))) / 1000)
            .max(1024) as usize;
        let (producer, consumer) = RingBuffer::<f32>::new(ring_frames * 2);
        let shared = Arc::new(RtShared::new(initial_sr));
        let format = output.start(consumer, Arc::clone(&shared))?;

        // Recompute exact ring_frames for actual device sample rate if different.
        let (producer, shared, ring_frames) = if format.sample_rate != initial_sr {
            output.stop();
            let exact_frames =
                ((u64::from(format.sample_rate) * u64::from(cfg.ring_ms.clamp(60, 1000))) / 1000)
                    .max(1024) as usize;
            let (p2, c2) = RingBuffer::<f32>::new(exact_frames * 2);
            let s2 = Arc::new(RtShared::new(format.sample_rate));
            output.start(c2, Arc::clone(&s2))?;
            (p2, s2, exact_frames)
        } else {
            (producer, shared, ring_frames)
        };

        let (dec_tx, dec_rx) = bounded::<DecoderMsg>(64);
        let dec_events = events.clone();
        let dec_shared = Arc::clone(&shared);
        let resample_q = cfg.resample;
        let dec_handle = thread::Builder::new()
            .name("aether-audio-dec".to_string())
            .spawn(move || {
                run_decoder_loop(
                    dec_rx,
                    dec_events,
                    opener,
                    producer,
                    dec_shared,
                    format,
                    ring_frames,
                    resample_q,
                );
            })
            .map_err(|e| AudioError::Output(format!("spawn decoder thread: {e}")))?;

        let (cmd_tx, cmd_rx) = bounded::<ControlMsg>(64);
        let ring_ms = cfg.ring_ms;
        let ctl_handle = thread::Builder::new()
            .name("aether-audio-ctl".to_string())
            .spawn(move || {
                let mut active_shared = shared;
                let mut active_format = format;

                loop {
                    // Check for unexpected hardware device loss and recover cleanly.
                    if device_lost.swap(false, Ordering::AcqRel) {
                        let _ = events.try_send(EngineEvent::DeviceLost);
                        let was_playing = active_shared.playing.load(Ordering::Acquire);
                        let prev_vol = active_shared.volume();
                        output.stop();

                        let new_frames = ((u64::from(active_format.sample_rate)
                            * u64::from(ring_ms.clamp(60, 1000)))
                            / 1000)
                            .max(1024) as usize;
                        let (p_new, c_new) = RingBuffer::<f32>::new(new_frames * 2);
                        let s_new = Arc::new(RtShared::new(active_format.sample_rate));
                        s_new.set_gain_raw(prev_vol);
                        s_new.playing.store(was_playing, Ordering::Release);

                        match output.start(c_new, Arc::clone(&s_new)) {
                            Ok(new_fmt) => {
                                active_shared = Arc::clone(&s_new);
                                active_format = new_fmt;
                                let _ = dec_tx.send(DecoderMsg::ReplaceProducer {
                                    producer: p_new,
                                    shared: s_new,
                                    format: new_fmt,
                                    ring_frames: new_frames,
                                });
                                let _ = events.try_send(EngineEvent::DevicesChanged);
                            }
                            Err(err) => {
                                let _ = events.try_send(EngineEvent::Error {
                                    session: None,
                                    error: err,
                                });
                            }
                        }
                    }

                    match cmd_rx.recv_timeout(Duration::from_millis(25)) {
                        Ok(ControlMsg::Shutdown) => break,
                        Ok(ControlMsg::Cmd(cmd)) => {
                            // Coalesce consecutive Seek commands in queue so scrubbing stays responsive.
                            let mut cmd = cmd;
                            if matches!(cmd, EngineCommand::Seek { .. }) {
                                while let Ok(next) = cmd_rx.try_recv() {
                                    match next {
                                        ControlMsg::Cmd(EngineCommand::Seek { ms }) => {
                                            cmd = EngineCommand::Seek { ms };
                                        }
                                        ControlMsg::Shutdown => {
                                            let _ = dec_tx.send(DecoderMsg::Shutdown);
                                            output.stop();
                                            let _ = dec_handle.join();
                                            return;
                                        }
                                        ControlMsg::Cmd(other) => {
                                            dispatch_cmd(cmd, &dec_tx, &active_shared);
                                            cmd = other;
                                            break;
                                        }
                                    }
                                }
                            }
                            dispatch_cmd(cmd, &dec_tx, &active_shared);
                        }
                        Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                        Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
                    }
                }

                let _ = dec_tx.send(DecoderMsg::Shutdown);
                output.stop();
                let _ = dec_handle.join();
            })
            .map_err(|e| AudioError::Output(format!("spawn controller thread: {e}")))?;

        Ok(Self {
            cmd_tx,
            ctl_handle: Some(ctl_handle),
        })
    }

    /// Sends a command to the engine without blocking UI threads.
    pub fn send(&self, cmd: EngineCommand) {
        let _ = self.cmd_tx.try_send(ControlMsg::Cmd(cmd));
    }

    /// Cleanly stops audio output and joins both engine threads.
    pub fn shutdown(mut self) {
        let _ = self.cmd_tx.send(ControlMsg::Shutdown);
        if let Some(h) = self.ctl_handle.take() {
            let _ = h.join();
        }
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.cmd_tx.try_send(ControlMsg::Shutdown);
        if let Some(h) = self.ctl_handle.take() {
            let _ = h.join();
        }
    }
}

fn dispatch_cmd(cmd: EngineCommand, dec_tx: &Sender<DecoderMsg>, shared: &RtShared) {
    match cmd {
        EngineCommand::Load {
            session,
            source,
            start_ms,
            autoplay,
            gain_db,
        } => {
            let _ = dec_tx.send(DecoderMsg::Load {
                session,
                source,
                start_ms,
                autoplay,
                gain_db,
            });
        }
        EngineCommand::Preload {
            session,
            source,
            gain_db,
        } => {
            let _ = dec_tx.send(DecoderMsg::Preload {
                session,
                source,
                gain_db,
            });
        }
        EngineCommand::CancelPreload => {
            let _ = dec_tx.send(DecoderMsg::CancelPreload);
        }
        EngineCommand::Play => {
            let _ = dec_tx.send(DecoderMsg::Play);
        }
        EngineCommand::Pause => {
            let _ = dec_tx.send(DecoderMsg::Pause);
        }
        EngineCommand::Stop => {
            let _ = dec_tx.send(DecoderMsg::Stop);
        }
        EngineCommand::Seek { ms } => {
            let _ = dec_tx.send(DecoderMsg::Seek { ms });
        }
        EngineCommand::SetVolume(v) => {
            shared.set_volume_linear(v);
        }
        EngineCommand::SetDevice(_) => {
            // Live device switching triggers output recreation in Stage 4 host integration.
        }
        EngineCommand::SetDsp(params) => {
            let _ = dec_tx.send(DecoderMsg::SetDsp(params));
        }
        EngineCommand::SetLoop(region) => {
            let _ = dec_tx.send(DecoderMsg::SetLoop(region));
        }
        EngineCommand::SetResponsive(on) => {
            let _ = dec_tx.send(DecoderMsg::SetResponsive(on));
        }
    }
}
