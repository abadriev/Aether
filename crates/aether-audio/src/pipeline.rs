use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::thread;
use std::time::{Duration, Instant};

use aether_domain::{DspParams, LoopRegion, SessionId};
use crossbeam_channel::{Receiver, Sender};
use rtrb::Producer;

use crate::command::{ResampleQuality, StreamFormat};
use crate::dsp::chain::FxChain;
use crate::dsp::fade::apply_tail_fade_out;
use crate::error::AudioResult;
use crate::event::{EngineEvent, EngineState};
use crate::loop_region::LoopController;
use crate::session::PlaybackSession;
use crate::shared::RtShared;
use crate::source::{SourceOpener, SourceSpec};
use crate::stats::EngineStats;

const POSITION_INTERVAL: Duration = Duration::from_millis(250);
const LEVELS_INTERVAL: Duration = Duration::from_millis(50);
const RESPONSIVE_RING_MS: u32 = 60;

pub(crate) enum DecoderMsg {
    Load {
        session: SessionId,
        source: SourceSpec,
        start_ms: u64,
        autoplay: bool,
        gain_db: f32,
    },
    Preload {
        session: SessionId,
        source: SourceSpec,
        gain_db: f32,
    },
    CancelPreload,
    Play,
    Pause,
    Stop,
    Seek {
        ms: u64,
    },
    SetDsp(Box<DspParams>),
    SetLoop(Option<LoopRegion>),
    SetResponsive(bool),
    ReplaceProducer {
        producer: Producer<f32>,
        shared: Arc<RtShared>,
        format: StreamFormat,
        ring_frames: usize,
    },
    Shutdown,
}

struct PendingTransition {
    at_output_frame: u64,
    from: SessionId,
    to: SessionId,
}

pub(crate) fn run_decoder_loop(
    rx: Receiver<DecoderMsg>,
    events: Sender<EngineEvent>,
    opener: Arc<dyn SourceOpener>,
    mut producer: Producer<f32>,
    mut shared: Arc<RtShared>,
    mut out_format: StreamFormat,
    mut ring_frames: usize,
    resample_quality: ResampleQuality,
) {
    let mut fx = match FxChain::new(
        out_format.sample_rate,
        out_format.sample_rate,
        resample_quality,
    ) {
        Ok(c) => c,
        Err(err) => {
            let _ = events.try_send(EngineEvent::Error {
                session: None,
                error: err,
            });
            return;
        }
    };
    let mut dsp_params = DspParams::default();
    let mut loop_ctrl = LoopController::new(out_format.sample_rate);
    let mut responsive = false;

    // Strictly bounded to at most 2 live sessions (`current` + `preloaded`).
    let mut current: Option<PlaybackSession> = None;
    let mut preloaded: Option<PlaybackSession> = None;

    let mut state = EngineState::Idle;
    let mut decoded_buf: Vec<f32> = Vec::with_capacity(8192);
    let mut processed_buf: Vec<f32> = Vec::with_capacity(16384);
    let mut out_queue: VecDeque<f32> = VecDeque::with_capacity(16384);

    // Output-frame timeline bookkeeping for audible position & exact gapless Transitioned events.
    let mut pushed_out_frames: u64 = 0;
    let mut base_source_ms: u64 = 0;
    let mut base_out_frame: u64 = 0;
    let mut transitions: VecDeque<PendingTransition> = VecDeque::new();
    let mut audible_session: Option<SessionId> = None;

    let mut last_pos_emit = Instant::now();
    let mut last_levels_emit = Instant::now();

    loop {
        // 1. Drain pending control messages without blocking while actively decoding.
        let mut should_shutdown = false;
        let should_block =
            current.is_none() || matches!(state, EngineState::Idle | EngineState::Stopped);

        if should_block {
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(msg) => {
                    handle_msg(
                        msg,
                        &mut should_shutdown,
                        &opener,
                        &events,
                        &mut producer,
                        &mut shared,
                        &mut out_format,
                        &mut ring_frames,
                        &mut fx,
                        &mut dsp_params,
                        &mut loop_ctrl,
                        &mut responsive,
                        &mut current,
                        &mut preloaded,
                        &mut state,
                        &mut out_queue,
                        &mut pushed_out_frames,
                        &mut base_source_ms,
                        &mut base_out_frame,
                        &mut transitions,
                        &mut audible_session,
                    );
                }
                Err(crossbeam_channel::RecvTimeoutError::Timeout) => {}
                Err(crossbeam_channel::RecvTimeoutError::Disconnected) => break,
            }
        }

        while let Ok(msg) = rx.try_recv() {
            handle_msg(
                msg,
                &mut should_shutdown,
                &opener,
                &events,
                &mut producer,
                &mut shared,
                &mut out_format,
                &mut ring_frames,
                &mut fx,
                &mut dsp_params,
                &mut loop_ctrl,
                &mut responsive,
                &mut current,
                &mut preloaded,
                &mut state,
                &mut out_queue,
                &mut pushed_out_frames,
                &mut base_source_ms,
                &mut base_out_frame,
                &mut transitions,
                &mut audible_session,
            );
            if should_shutdown {
                break;
            }
        }
        if should_shutdown {
            break;
        }

        // 2. Emit exact gapless Transitioned events when RT frames_played crosses boundary.
        let played = shared.frames_played.load(Ordering::Acquire);
        while let Some(front) = transitions.front() {
            if played >= front.at_output_frame {
                let tr = transitions.pop_front().expect("checked front");
                audible_session = Some(tr.to);
                base_source_ms = 0;
                base_out_frame = tr.at_output_frame;
                let _ = events.try_send(EngineEvent::Transitioned {
                    from: tr.from,
                    to: tr.to,
                });
            } else {
                break;
            }
        }

        // 3. Emit Position (<= 4 Hz) and responsive Levels (<= 20 Hz).
        if matches!(state, EngineState::Playing | EngineState::Paused)
            && let Some(sess_id) = audible_session
            && last_pos_emit.elapsed() >= POSITION_INTERVAL
        {
            let ms = estimate_audible_ms(
                played,
                base_out_frame,
                base_source_ms,
                out_format.sample_rate,
                dsp_params.speed,
                fx.latency_source_frames(),
                current
                    .as_ref()
                    .map(|s| s.info.sample_rate)
                    .unwrap_or(out_format.sample_rate),
            );
            let _ = events.try_send(EngineEvent::Position {
                session: sess_id,
                ms,
                at: Instant::now(),
            });
            last_pos_emit = Instant::now();
        }

        if responsive
            && matches!(state, EngineState::Playing)
            && last_levels_emit.elapsed() >= LEVELS_INTERVAL
        {
            let m = fx.take_meter();
            let _ = events.try_send(EngineEvent::Levels {
                peak_l_db: m.peak_l_db,
                peak_r_db: m.peak_r_db,
                gain_reduction_db: m.gain_reduction_db,
            });
            last_levels_emit = Instant::now();
        }

        // 4. Push queued processed samples into the lock-free ring respecting responsive fill cap.
        let target_fill_frames = if responsive {
            (((u64::from(out_format.sample_rate) * u64::from(RESPONSIVE_RING_MS)) / 1000) as usize)
                .clamp(256, ring_frames)
        } else {
            ring_frames
        };

        let free_samples = producer.slots();
        let filled_frames = ring_frames.saturating_sub(free_samples / 2);
        let allowed_push_frames = target_fill_frames.saturating_sub(filled_frames);
        let push_samples = (allowed_push_frames * 2).min(out_queue.len());

        if push_samples >= 2 {
            let even_samples = push_samples & !1;
            if let Ok(mut chunk) = producer.write_chunk(even_samples) {
                let (first, second) = chunk.as_mut_slices();
                for s in first.iter_mut() {
                    *s = out_queue.pop_front().unwrap_or(0.0);
                }
                for s in second.iter_mut() {
                    *s = out_queue.pop_front().unwrap_or(0.0);
                }
                chunk.commit_all();
                pushed_out_frames += (even_samples / 2) as u64;
            }
        }

        // 5. If all samples were pushed and RT callback finished draining, emit Ended.
        if shared.stream_eof.load(Ordering::Acquire) {
            if shared.playback_drained.load(Ordering::Acquire) {
                if let Some(ended_id) = audible_session.take() {
                    let _ = events.try_send(EngineEvent::Stats(EngineStats {
                        underruns: shared.underruns.load(Ordering::Relaxed),
                        ring_filled_frames: 0,
                        ring_capacity_frames: ring_frames,
                    }));
                    let _ = events.try_send(EngineEvent::Ended { session: ended_id });
                }
                current = None;
                state = EngineState::Idle;
                shared.playing.store(false, Ordering::Release);
                let _ = events.try_send(EngineEvent::State {
                    session: None,
                    state: EngineState::Idle,
                });
            } else {
                thread::sleep(Duration::from_millis(2));
            }
            continue;
        }

        // 6. Decode next packet if our staging queue is low.
        if out_queue.len() >= 4096 || current.is_none() {
            thread::sleep(Duration::from_millis(2));
            continue;
        }

        let Some(sess) = current.as_mut() else {
            continue;
        };

        decoded_buf.clear();
        let chunk_start_frame = sess.source_frame;
        match sess.decoder.next_packet(&mut decoded_buf) {
            Ok(0) => {
                // End of current track!
                if let Some(next_sess) = preloaded.take() {
                    // Seamless gapless transition: keep FxChain reverb/delay tails alive!
                    let from_id = sess.id;
                    let to_id = next_sess.id;
                    let next_sr = next_sess.info.sample_rate;
                    let next_dur = next_sess.info.duration_ms;
                    let next_rg = next_sess.replaygain_db;

                    // Record transition boundary after all samples already queued for `from`.
                    let boundary_out_frame = pushed_out_frames + (out_queue.len() / 2) as u64;
                    transitions.push_back(PendingTransition {
                        at_output_frame: boundary_out_frame,
                        from: from_id,
                        to: to_id,
                    });

                    loop_ctrl.set_sample_rate(next_sr);
                    loop_ctrl.clear_pending();
                    if let Err(err) = fx.set_rates(next_sr, out_format.sample_rate) {
                        let _ = events.try_send(EngineEvent::Error {
                            session: Some(to_id),
                            error: err,
                        });
                    }
                    let mut next_dsp = dsp_params;
                    next_dsp.replaygain_db = next_rg;
                    let _ = fx.apply_params(next_dsp, false);

                    current = Some(next_sess);
                    let _ = events.try_send(EngineEvent::Started {
                        session: to_id,
                        duration_ms: next_dur,
                        format: out_format,
                    });
                } else {
                    // No preloaded track -> flush DSP tails and mark EOF.
                    processed_buf.clear();
                    if let Err(err) = fx.flush(&mut processed_buf, responsive) {
                        tracing::debug!(?err, "fx flush warning");
                    }
                    out_queue.extend(processed_buf.drain(..));
                    if out_queue.is_empty() {
                        shared.stream_eof.store(true, Ordering::Release);
                    } else {
                        // Drain remaining staging samples first, then set stream_eof on next pass
                        // by marking current = None while keeping audible_session intact.
                        current = None;
                        // Push everything we can right away, then mark EOF once staging empties.
                        drain_remaining_to_ring(
                            &mut producer,
                            &mut out_queue,
                            &mut pushed_out_frames,
                            &shared,
                        );
                        shared.stream_eof.store(true, Ordering::Release);
                    }
                }
            }
            Ok(frames_read) => {
                let mut wrapped_to_a: Option<u64> = None;
                if loop_ctrl.region().is_some() {
                    wrapped_to_a = loop_ctrl.apply(chunk_start_frame, &mut decoded_buf);
                }
                sess.source_frame += frames_read as u64;

                processed_buf.clear();
                if let Err(err) = fx.process(&decoded_buf, &mut processed_buf, responsive) {
                    let _ = events.try_send(EngineEvent::Error {
                        session: Some(sess.id),
                        error: err,
                    });
                    continue;
                }
                out_queue.extend(processed_buf.drain(..));

                if let Some(a_ms) = wrapped_to_a {
                    match sess.seek_ms(a_ms) {
                        Ok(landed_ms) => {
                            base_source_ms = landed_ms;
                            base_out_frame = pushed_out_frames + (out_queue.len() / 2) as u64;
                            let _ = events.try_send(EngineEvent::LoopWrapped { session: sess.id });
                        }
                        Err(err) => {
                            let _ = events.try_send(EngineEvent::Error {
                                session: Some(sess.id),
                                error: err,
                            });
                        }
                    }
                }
            }
            Err(err) => {
                let sid = sess.id;
                let _ = events.try_send(EngineEvent::Error {
                    session: Some(sid),
                    error: err,
                });
                current = None;
                state = EngineState::Stopped;
                shared.playing.store(false, Ordering::Release);
                let _ = events.try_send(EngineEvent::State {
                    session: Some(sid),
                    state: EngineState::Stopped,
                });
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_msg(
    msg: DecoderMsg,
    should_shutdown: &mut bool,
    opener: &Arc<dyn SourceOpener>,
    events: &Sender<EngineEvent>,
    producer: &mut Producer<f32>,
    shared: &mut Arc<RtShared>,
    out_format: &mut StreamFormat,
    ring_frames: &mut usize,
    fx: &mut FxChain,
    dsp_params: &mut DspParams,
    loop_ctrl: &mut LoopController,
    responsive: &mut bool,
    current: &mut Option<PlaybackSession>,
    preloaded: &mut Option<PlaybackSession>,
    state: &mut EngineState,
    out_queue: &mut VecDeque<f32>,
    pushed_out_frames: &mut u64,
    base_source_ms: &mut u64,
    base_out_frame: &mut u64,
    transitions: &mut VecDeque<PendingTransition>,
    audible_session: &mut Option<SessionId>,
) {
    match msg {
        DecoderMsg::Load {
            session,
            source,
            start_ms,
            autoplay,
            gain_db,
        } => {
            *state = EngineState::Loading;
            let _ = events.try_send(EngineEvent::State {
                session: Some(session),
                state: EngineState::Loading,
            });

            // Fade out any queued tail gently and flush ring before opening new session.
            request_rt_flush(shared);
            out_queue.clear();
            transitions.clear();
            *preloaded = None;
            *current = None;

            match PlaybackSession::open(session, &source, opener.as_ref(), gain_db) {
                Ok(mut sess) => {
                    let landed_ms = if start_ms > 0 {
                        sess.seek_ms(start_ms).unwrap_or(0)
                    } else {
                        0
                    };
                    if let Err(err) = fx.set_rates(sess.info.sample_rate, out_format.sample_rate) {
                        let _ = events.try_send(EngineEvent::Error {
                            session: Some(session),
                            error: err,
                        });
                    }
                    fx.reset_state();
                    let mut effective_dsp = *dsp_params;
                    effective_dsp.replaygain_db = gain_db;
                    let _ = fx.apply_params(effective_dsp, true);

                    loop_ctrl.set_sample_rate(sess.info.sample_rate);
                    loop_ctrl.clear_pending();

                    let duration_ms = sess.info.duration_ms;
                    *current = Some(sess);
                    *audible_session = Some(session);
                    *pushed_out_frames = 0;
                    *base_source_ms = landed_ms;
                    *base_out_frame = 0;

                    // Unity fade on immediate autoplay preserves bit-exact start for neutral tests.
                    shared.reset_stream_flags(autoplay);
                    shared.playing.store(autoplay, Ordering::Release);
                    *state = if autoplay {
                        EngineState::Playing
                    } else {
                        EngineState::Paused
                    };

                    let _ = events.try_send(EngineEvent::Started {
                        session,
                        duration_ms,
                        format: *out_format,
                    });
                    let _ = events.try_send(EngineEvent::State {
                        session: Some(session),
                        state: *state,
                    });
                }
                Err(err) => {
                    *state = EngineState::Idle;
                    *audible_session = None;
                    shared.playing.store(false, Ordering::Release);
                    let _ = events.try_send(EngineEvent::Error {
                        session: Some(session),
                        error: err,
                    });
                    let _ = events.try_send(EngineEvent::State {
                        session: None,
                        state: EngineState::Idle,
                    });
                }
            }
        }
        DecoderMsg::Preload {
            session,
            source,
            gain_db,
        } => {
            *preloaded = None;
            match PlaybackSession::open(session, &source, opener.as_ref(), gain_db) {
                Ok(sess) => *preloaded = Some(sess),
                Err(err) => {
                    let _ = events.try_send(EngineEvent::Error {
                        session: Some(session),
                        error: err,
                    });
                }
            }
        }
        DecoderMsg::CancelPreload => {
            *preloaded = None;
        }
        DecoderMsg::Play => {
            if current.is_some() {
                shared.playing.store(true, Ordering::Release);
                *state = EngineState::Playing;
                let _ = events.try_send(EngineEvent::State {
                    session: *audible_session,
                    state: EngineState::Playing,
                });
            }
        }
        DecoderMsg::Pause => {
            if current.is_some() {
                shared.playing.store(false, Ordering::Release);
                *state = EngineState::Paused;
                let _ = events.try_send(EngineEvent::State {
                    session: *audible_session,
                    state: EngineState::Paused,
                });
            }
        }
        DecoderMsg::Stop => {
            shared.playing.store(false, Ordering::Release);
            let mut tail: Vec<f32> = out_queue.drain(..).collect();
            apply_tail_fade_out(&mut tail, 128);
            request_rt_flush(shared);
            *current = None;
            *preloaded = None;
            *audible_session = None;
            transitions.clear();
            fx.reset_state();
            loop_ctrl.clear_pending();
            *state = EngineState::Stopped;
            let _ = events.try_send(EngineEvent::State {
                session: None,
                state: EngineState::Stopped,
            });
        }
        DecoderMsg::Seek { ms } => {
            if let Some(sess) = current.as_mut() {
                request_rt_flush(shared);
                out_queue.clear();
                transitions.clear();
                fx.reset_state();
                loop_ctrl.clear_pending();
                match sess.seek_ms(ms) {
                    Ok(landed_ms) => {
                        let was_playing = shared.playing.load(Ordering::Acquire);
                        shared.reset_stream_flags(was_playing);
                        *pushed_out_frames = 0;
                        *base_source_ms = landed_ms;
                        *base_out_frame = 0;
                        let _ = events.try_send(EngineEvent::Position {
                            session: sess.id,
                            ms: landed_ms,
                            at: Instant::now(),
                        });
                    }
                    Err(err) => {
                        let _ = events.try_send(EngineEvent::Error {
                            session: Some(sess.id),
                            error: err,
                        });
                    }
                }
            }
        }
        DecoderMsg::SetDsp(new_params) => {
            *dsp_params = *new_params;
            let mut effective = *dsp_params;
            if let Some(sess) = current.as_ref() {
                effective.replaygain_db = sess.replaygain_db;
            }
            if let Err(err) = fx.apply_params(effective, false) {
                let _ = events.try_send(EngineEvent::Error {
                    session: *audible_session,
                    error: err,
                });
                return;
            }

            // In responsive Sound Lab mode, flush buffered ring audio and re-render from
            // the currently audible position so slider tweaks are heard within <= 80 ms.
            if *responsive
                && let Some(sess) = current.as_mut()
                && matches!(*state, EngineState::Playing | EngineState::Paused)
            {
                let played = shared.frames_played.load(Ordering::Acquire);
                let audible_ms = estimate_audible_ms(
                    played,
                    *base_out_frame,
                    *base_source_ms,
                    out_format.sample_rate,
                    dsp_params.speed,
                    fx.latency_source_frames(),
                    sess.info.sample_rate,
                );
                request_rt_flush(shared);
                out_queue.clear();
                if let Ok(landed) = sess.seek_ms(audible_ms) {
                    let was_playing = shared.playing.load(Ordering::Acquire);
                    shared.reset_stream_flags(was_playing);
                    *pushed_out_frames = 0;
                    *base_source_ms = landed;
                    *base_out_frame = 0;
                }
            }
        }
        DecoderMsg::SetLoop(region) => {
            loop_ctrl.set_region(region);
        }
        DecoderMsg::SetResponsive(on) => {
            *responsive = on;
        }
        DecoderMsg::ReplaceProducer {
            producer: new_prod,
            shared: new_shared,
            format: new_fmt,
            ring_frames: new_ring_frames,
        } => {
            *producer = new_prod;
            *shared = new_shared;
            *out_format = new_fmt;
            *ring_frames = new_ring_frames;
            if let Some(sess) = current.as_ref() {
                let _ = fx.set_rates(sess.info.sample_rate, new_fmt.sample_rate);
            }
        }
        DecoderMsg::Shutdown => {
            shared.playing.store(false, Ordering::Release);
            *current = None;
            *preloaded = None;
            *should_shutdown = true;
        }
    }
}

/// Executes the atomic flush handshake with the RT callback (bounded wait <= 40 ms).
fn request_rt_flush(shared: &RtShared) {
    shared.flush_requested.store(true, Ordering::Release);
    let start = Instant::now();
    while shared.flush_requested.load(Ordering::Acquire) {
        if start.elapsed() >= Duration::from_millis(40) {
            break;
        }
        thread::sleep(Duration::from_millis(1));
    }
}

fn drain_remaining_to_ring(
    producer: &mut Producer<f32>,
    out_queue: &mut VecDeque<f32>,
    pushed_out_frames: &mut u64,
    shared: &RtShared,
) {
    let deadline = Instant::now() + Duration::from_secs(2);
    while out_queue.len() >= 2 && Instant::now() < deadline {
        if shared.flush_requested.load(Ordering::Acquire) {
            break;
        }
        let avail = producer.slots().min(out_queue.len()) & !1;
        if avail >= 2 {
            if let Ok(mut chunk) = producer.write_chunk(avail) {
                let (first, second) = chunk.as_mut_slices();
                for s in first.iter_mut() {
                    *s = out_queue.pop_front().unwrap_or(0.0);
                }
                for s in second.iter_mut() {
                    *s = out_queue.pop_front().unwrap_or(0.0);
                }
                chunk.commit_all();
                *pushed_out_frames += (avail / 2) as u64;
            }
        } else {
            thread::sleep(Duration::from_millis(1));
        }
    }
}

fn estimate_audible_ms(
    frames_played: u64,
    base_out_frame: u64,
    base_source_ms: u64,
    out_sample_rate: u32,
    speed: f32,
    latency_source_frames: usize,
    src_sample_rate: u32,
) -> u64 {
    let delta_out_frames = frames_played.saturating_sub(base_out_frame);
    let elapsed_out_ms = (delta_out_frames as f64 * 1000.0) / f64::from(out_sample_rate.max(8000));
    let elapsed_src_ms = (elapsed_out_ms * f64::from(speed.clamp(0.5, 2.0))).round() as u64;
    let latency_ms = (latency_source_frames as u64 * 1000) / u64::from(src_sample_rate.max(8000));
    base_source_ms
        .saturating_add(elapsed_src_ms)
        .saturating_sub(latency_ms)
}

#[allow(dead_code)]
fn _check_send<T: Send>() {}
#[allow(dead_code)]
fn _assert_types() {
    let _ = _check_send::<AudioResult<()>>;
}
