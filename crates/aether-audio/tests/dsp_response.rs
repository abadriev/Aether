use std::f32::consts::TAU;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_audio::dsp::chain::FxChain;
use aether_audio::dsp::meter::linear_to_db;
use aether_audio::{
    AudioEngine, CaptureOutput, DefaultSourceOpener, EngineCommand, EngineConfig, EngineEvent,
    ResampleQuality, SourceSpec,
};
use aether_domain::{
    CompressorParams, DelayParams, DspParams, EqBand, EqParams, FilterKind, FxParams, LimiterMode,
    ReverbParams, SessionId, SpeedMode, StereoParams,
};
use crossbeam_channel::bounded;

fn gen_stereo_sine(freq_hz: f32, sample_rate: u32, duration_s: f32, amp: f32) -> Vec<f32> {
    let frames = (sample_rate as f32 * duration_s).round() as usize;
    let mut out = Vec::with_capacity(frames * 2);
    for n in 0..frames {
        let s = amp * (TAU * freq_hz * (n as f32) / (sample_rate as f32)).sin();
        out.push(s);
        out.push(s);
    }
    out
}

fn rms_left(stereo: &[f32]) -> f32 {
    let frames = stereo.len() / 2;
    if frames == 0 {
        return 0.0;
    }
    let sum_sq: f64 = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| f64::from(f[0]) * f64::from(f[0]))
        .sum();
    (sum_sq / frames as f64).sqrt() as f32
}

/// High-precision frequency estimate via parabolic-interpolated zero-crossing spacing.
fn estimate_freq_hz(stereo: &[f32], sample_rate: u32) -> f64 {
    let frames = stereo.len() / 2;
    let start = frames / 4;
    let end = (frames * 3) / 4;

    let mut first_cross: Option<f64> = None;
    let mut last_cross: Option<f64> = None;
    let mut count = 0usize;

    for i in (start + 1)..end {
        let prev = stereo[(i - 1) * 2];
        let curr = stereo[i * 2];
        if prev <= 0.0 && curr > 0.0 {
            let frac = f64::from(-prev) / f64::from(curr - prev);
            let exact = (i - 1) as f64 + frac;
            if first_cross.is_none() {
                first_cross = Some(exact);
            }
            last_cross = Some(exact);
            count += 1;
        }
    }
    let cycles = (count.saturating_sub(1)) as f64;
    let span_samples = last_cross.unwrap_or(1.0) - first_cross.unwrap_or(0.0);
    (cycles * f64::from(sample_rate)) / span_samples
}

fn empty_bands() -> [EqBand; 10] {
    let freqs = [
        31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ];
    std::array::from_fn(|i| EqBand {
        enabled: false,
        kind: FilterKind::Peaking,
        freq_hz: freqs[i],
        gain_db: 0.0,
        q: 1.414,
    })
}

#[test]
fn eq_response_within_half_db_of_target() {
    let sr = 48_000u32;
    let mut bands = empty_bands();
    bands[5] = EqBand {
        enabled: true,
        kind: FilterKind::Peaking,
        freq_hz: 1000.0,
        gain_db: 6.0,
        q: 1.414,
    };
    bands[3] = EqBand {
        enabled: true,
        kind: FilterKind::Peaking,
        freq_hz: 250.0,
        gain_db: -6.0,
        q: 1.414,
    };

    let params = DspParams {
        fx: FxParams {
            eq: Some(EqParams {
                preamp_db: 0.0,
                bands,
            }),
            limiter: LimiterMode::Off,
            ..Default::default()
        },
        ..Default::default()
    };

    for (test_freq, expected_db) in [(1000.0f32, 6.0f32), (250.0f32, -6.0f32)] {
        let mut fx = FxChain::new(sr, sr, ResampleQuality::High).expect("fx");
        fx.apply_params(params, true).expect("apply");
        let input = gen_stereo_sine(test_freq, sr, 0.5, 0.25);
        let mut out = Vec::new();
        fx.process(&input, &mut out, false).expect("process");

        // Measure steady-state second half after filter transient settles.
        let half = (out.len() / 4) * 2;
        let in_rms = rms_left(&input[half..]);
        let out_rms = rms_left(&out[half..]);
        let measured_db = linear_to_db(out_rms / in_rms);
        assert!(
            (measured_db - expected_db).abs() <= 0.5,
            "EQ at {test_freq} Hz: expected {expected_db:.2} dB, measured {measured_db:.2} dB"
        );
    }
}

#[test]
fn pitch_accuracy_within_1_cent_and_tempo_within_half_percent() {
    let sr = 48_000u32;
    let sine_440 = gen_stereo_sine(440.0, sr, 3.0, 0.5);

    // 1. Pitch shift +200 cents (whole tone -> 440 * 2^(2/12) = 493.8833 Hz).
    {
        let mut fx = FxChain::new(sr, sr, ResampleQuality::High).expect("fx");
        let params = DspParams {
            pitch_cents: 200,
            speed: 1.0,
            speed_mode: SpeedMode::Independent,
            fx: FxParams {
                limiter: LimiterMode::Off,
                ..Default::default()
            },
            ..Default::default()
        };
        fx.apply_params(params, true).expect("apply");
        let mut out = Vec::new();
        fx.process(&sine_440, &mut out, false).expect("process");
        fx.flush(&mut out, false).expect("flush");

        let est_hz = estimate_freq_hz(&out, sr);
        let expected_hz = 440.0 * 2.0f64.powf(200.0 / 1200.0);
        let err_cents = 1200.0 * (est_hz / expected_hz).log2().abs();
        assert!(
            err_cents <= 1.0,
            "pitch shift error {err_cents:.3} cents > 1.0 cent (expected {expected_hz:.2} Hz, got {est_hz:.2} Hz)"
        );
    }

    // 2. Tempo stretch (1.25x and 0.80x) duration within ±0.5%.
    for speed in [1.25f32, 0.80f32] {
        let mut fx = FxChain::new(sr, sr, ResampleQuality::High).expect("fx");
        let params = DspParams {
            speed,
            pitch_cents: 0,
            speed_mode: SpeedMode::Independent,
            fx: FxParams {
                limiter: LimiterMode::Off,
                ..Default::default()
            },
            ..Default::default()
        };
        fx.apply_params(params, true).expect("apply");
        let mut out = Vec::new();
        fx.process(&sine_440, &mut out, false).expect("process");
        fx.flush(&mut out, false).expect("flush");

        let in_frames = (sine_440.len() / 2) as f64;
        let out_frames = (out.len() / 2) as f64;
        let expected_frames = in_frames / f64::from(speed);
        let rel_err_pct = ((out_frames - expected_frames).abs() / expected_frames) * 100.0;
        assert!(
            rel_err_pct <= 0.5,
            "tempo {speed}x duration error {rel_err_pct:.3}% > 0.5% (expected {expected_frames:.0}, got {out_frames:.0})"
        );
    }
}

#[test]
fn responsive_mode_applies_dsp_change_within_80ms() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/sine_16_44.flac");
    let (ev_tx, ev_rx) = bounded(128);
    let (capture, buf) = CaptureOutput::new(44_100, 2);

    let engine = AudioEngine::spawn(
        EngineConfig::default(),
        Arc::new(DefaultSourceOpener),
        Box::new(capture),
        ev_tx,
    )
    .expect("spawn");

    engine.send(EngineCommand::SetResponsive(true));
    engine.send(EngineCommand::Load {
        session: SessionId(1),
        source: SourceSpec::File(path),
        start_ms: 0,
        autoplay: true,
        gain_db: 0.0,
    });

    // Wait until some initial audio has been produced.
    let start_wait = Instant::now();
    while buf.lock().len() < 2048 && start_wait.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(2));
    }
    let before_len = buf.lock().len();

    // Send -18 dB gain cut and measure how fast output amplitude drops in responsive mode.
    let t_cmd = Instant::now();
    engine.send(EngineCommand::SetDsp(Box::new(DspParams {
        gain_db: -18.0,
        ..Default::default()
    })));

    let mut applied_latency: Option<Duration> = None;
    let deadline = Instant::now() + Duration::from_secs(2);
    while Instant::now() < deadline {
        let cur_len = buf.lock().len();
        if cur_len >= before_len + 1024 {
            let guard = buf.lock();
            let tail = &guard[cur_len - 512..cur_len];
            let peak = tail.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
            if peak < 0.05 {
                applied_latency = Some(t_cmd.elapsed());
                break;
            }
        }
        std::thread::sleep(Duration::from_millis(2));
    }

    // Drain events briefly to ensure no errors.
    while let Ok(ev) = ev_rx.try_recv() {
        if let EngineEvent::Error { error, .. } = ev {
            panic!("engine error: {error}");
        }
    }
    engine.shutdown();

    let latency = applied_latency.expect("DSP gain change never took effect");
    assert!(
        latency <= Duration::from_millis(80),
        "responsive DSP latency {:.2} ms exceeded 80 ms budget",
        latency.as_secs_f64() * 1000.0
    );
}

#[test]
fn full_fx_chain_benchmark_runs_faster_than_realtime() {
    let sr = 48_000u32;
    let audio = gen_stereo_sine(440.0, sr, 5.0, 0.4);
    let mut bands = empty_bands();
    bands[1].enabled = true;
    bands[1].gain_db = 4.0;
    bands[5].enabled = true;
    bands[5].gain_db = -2.0;

    let full_params = DspParams {
        speed: 0.85,
        pitch_cents: -150,
        speed_mode: SpeedMode::Independent,
        gain_db: 1.5,
        replaygain_db: 0.0,
        fx: FxParams {
            version: 1,
            eq: Some(EqParams {
                preamp_db: 0.0,
                bands,
            }),
            compressor: Some(CompressorParams {
                threshold_db: -14.0,
                ratio: 3.0,
                attack_ms: 10.0,
                release_ms: 120.0,
                makeup_db: 1.0,
                mix: 0.8,
            }),
            delay: Some(DelayParams {
                time_ms: 280.0,
                feedback: 0.35,
                damping_hz: 6000.0,
                mix: 0.2,
            }),
            reverb: Some(ReverbParams {
                room_size: 0.7,
                decay: 0.6,
                predelay_ms: 25.0,
                damping: 0.4,
                width: 0.9,
                mix: 0.25,
            }),
            stereo: StereoParams {
                balance: 0.0,
                width: 1.2,
                mono: false,
                swap_lr: false,
            },
            limiter: LimiterMode::Auto,
        },
        stems: None,
    };

    let mut fx = FxChain::new(sr, 44_100, ResampleQuality::High).expect("fx");
    fx.apply_params(full_params, true).expect("apply");
    let mut out = Vec::new();
    let t0 = Instant::now();
    fx.process(&audio, &mut out, true).expect("process");
    fx.flush(&mut out, true).expect("flush");
    let elapsed = t0.elapsed();

    assert!(out.iter().all(|s| s.is_finite()));
    let peak = out.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    assert!(peak <= 0.92, "limiter failed to cap peak: {peak}");
    // Even in debug mode, 5 seconds of audio must render well below 5 seconds.
    assert!(
        elapsed < Duration::from_secs(5),
        "full FxChain too slow: {elapsed:?} for 5 s audio"
    );
}
