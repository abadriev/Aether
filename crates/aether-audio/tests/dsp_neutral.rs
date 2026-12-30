use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_audio::ring::drain_rt_callback;
use aether_audio::{
    AudioEngine, CaptureOutput, DefaultSourceOpener, EngineCommand, EngineConfig, EngineEvent,
    RtShared, SourceSpec, decode_file_raw, render_file_with_fx,
};
use aether_domain::{DspParams, SessionId};
use assert_no_alloc::{AllocDisabler, assert_no_alloc};
use crossbeam_channel::bounded;
use rtrb::RingBuffer;

#[global_allocator]
static A: AllocDisabler = AllocDisabler;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn neutral_dsp_is_bit_exact_and_rt_callback_performs_zero_allocations() {
    let path = fixtures_dir().join("sine_16_44.flac");
    let (raw_fmt, raw) = decode_file_raw(&path).expect("raw decode");

    // 1. Offline FxChain with neutral DspParams must be bit-for-bit identical.
    let (fx_fmt, rendered) =
        render_file_with_fx(&path, DspParams::default(), Some(raw_fmt.sample_rate))
            .expect("fx render");
    assert_eq!(fx_fmt, raw_fmt);
    assert_eq!(rendered.len(), raw.len());
    for (i, (&a, &b)) in raw.iter().zip(rendered.iter()).enumerate() {
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "bit mismatch at sample {i}: raw={a} rendered={b}"
        );
    }

    // 2. Full AudioEngine + CaptureOutput at unity volume and matching sample rate is bit-for-bit identical.
    let (ev_tx, ev_rx) = bounded(128);
    let (capture, buf) = CaptureOutput::new(raw_fmt.sample_rate, 2);
    let engine = AudioEngine::spawn(
        EngineConfig::default(),
        Arc::new(DefaultSourceOpener),
        Box::new(capture),
        ev_tx,
    )
    .expect("spawn");
    engine.send(EngineCommand::Load {
        session: SessionId(1),
        source: SourceSpec::File(path),
        start_ms: 0,
        autoplay: true,
        gain_db: 0.0,
    });

    let deadline = Instant::now() + Duration::from_secs(10);
    let mut ended = false;
    while Instant::now() < deadline {
        if let Ok(EngineEvent::Ended { .. }) = ev_rx.recv_timeout(Duration::from_millis(50)) {
            ended = true;
            break;
        }
    }
    engine.shutdown();
    assert!(ended, "engine did not finish playback");

    let captured = buf.lock();
    assert_eq!(captured.len(), raw.len(), "captured length must match raw");
    for (i, (&a, &b)) in raw.iter().zip(captured.iter()).enumerate() {
        assert_eq!(
            a.to_bits(),
            b.to_bits(),
            "engine bit mismatch at sample {i}: raw={a} captured={b}"
        );
    }

    // 3. Prove RT audio callback allocates strictly ZERO bytes under `assert_no_alloc`.
    let (mut prod, mut cons) = RingBuffer::<f32>::new(4096);
    let shared = RtShared::new(48_000);
    shared
        .playing
        .store(true, std::sync::atomic::Ordering::Release);
    shared.set_fade_gain(1.0);
    if let Ok(mut w) = prod.write_chunk(1024) {
        let (a, b) = w.as_mut_slices();
        a.fill(0.25);
        b.fill(0.25);
        w.commit_all();
    }
    let mut out = [0.0f32; 512];
    assert_no_alloc(|| {
        drain_rt_callback(&mut cons, &shared, &mut out, 2);
        shared
            .flush_requested
            .store(true, std::sync::atomic::Ordering::Release);
        drain_rt_callback(&mut cons, &shared, &mut out, 2);
    });
}
