use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_audio::{
    AudioEngine, CaptureOutput, DefaultSourceOpener, EngineCommand, EngineConfig, EngineEvent,
    SourceSpec,
};
use aether_domain::{LoopRegion, SessionId};
use crossbeam_channel::bounded;

#[test]
fn ab_loop_wraps_multiple_times_with_smooth_splice() {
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

    engine.send(EngineCommand::SetLoop(Some(LoopRegion {
        a_ms: 400,
        b_ms: 900,
    })));
    engine.send(EngineCommand::Load {
        session: SessionId(1),
        source: SourceSpec::File(path),
        start_ms: 400,
        autoplay: true,
        gain_db: 0.0,
    });

    let mut wraps = 0usize;
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline && wraps < 3 {
        if let Ok(ev) = ev_rx.recv_timeout(Duration::from_millis(50)) {
            match ev {
                EngineEvent::LoopWrapped { session } => {
                    assert_eq!(session, SessionId(1));
                    wraps += 1;
                }
                EngineEvent::Error { error, .. } => panic!("engine error: {error}"),
                _ => {}
            }
        }
    }

    engine.send(EngineCommand::Stop);
    engine.shutdown();

    assert!(wraps >= 2, "expected at least 2 loop wraps, got {wraps}");
    let samples = buf.lock();
    assert!(
        samples.len() > 44_100 * 2,
        "expected >1s of looped stereo audio"
    );
    assert!(samples.iter().all(|s| s.is_finite()));

    // Verify no hard click (jump > 0.25) anywhere in the captured looped audio.
    let mut max_jump = 0.0f32;
    let frames = samples.len() / 2;
    for f in 1..frames {
        let dl = (samples[f * 2] - samples[(f - 1) * 2]).abs();
        let dr = (samples[f * 2 + 1] - samples[(f - 1) * 2 + 1]).abs();
        max_jump = max_jump.max(dl).max(dr);
    }
    assert!(
        max_jump < 0.25,
        "A-B loop splice produced click: max sample jump = {max_jump:.4}"
    );
}
