use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_audio::{
    AudioEngine, CaptureOutput, DefaultSourceOpener, EngineCommand, EngineConfig, EngineEvent,
    SourceSpec,
};
use aether_domain::SessionId;
use crossbeam_channel::bounded;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn gapless_split_sine_transitions_without_discontinuity() {
    let part1 = fixtures_dir().join("gapless_part1.flac");
    let part2 = fixtures_dir().join("gapless_part2.flac");
    assert!(
        part1.exists() && part2.exists(),
        "run tools/make-fixtures.ps1"
    );

    let (ev_tx, ev_rx) = bounded(128);
    let (capture, buf) = CaptureOutput::new(48_000, 2);
    let engine = AudioEngine::spawn(
        EngineConfig::default(),
        Arc::new(DefaultSourceOpener),
        Box::new(capture),
        ev_tx,
    )
    .expect("spawn engine");

    engine.send(EngineCommand::Load {
        session: SessionId(1),
        source: SourceSpec::File(part1),
        start_ms: 0,
        autoplay: true,
        gain_db: 0.0,
    });
    engine.send(EngineCommand::Preload {
        session: SessionId(2),
        source: SourceSpec::File(part2),
        gain_db: 0.0,
    });

    let mut saw_transition = false;
    let mut saw_ended = false;
    let deadline = Instant::now() + Duration::from_secs(10);
    while Instant::now() < deadline {
        match ev_rx.recv_timeout(Duration::from_millis(50)) {
            Ok(EngineEvent::Transitioned { from, to }) => {
                assert_eq!(from, SessionId(1));
                assert_eq!(to, SessionId(2));
                saw_transition = true;
            }
            Ok(EngineEvent::Ended { session }) => {
                assert_eq!(session, SessionId(2));
                saw_ended = true;
                break;
            }
            Ok(EngineEvent::Error { error, .. }) => panic!("engine error: {error}"),
            _ => {}
        }
    }

    engine.shutdown();
    assert!(saw_transition, "expected Transitioned(1 -> 2) event");
    assert!(saw_ended, "expected Ended(2) event");

    let samples = buf.lock();
    let total_frames = samples.len() / 2;
    assert!(
        (191_000..=193_000).contains(&total_frames),
        "expected ~4.0 s (192000 frames), got {total_frames}"
    );

    // Check continuity across the 2.0 s splice boundary (frame 96_000 +/- 128 frames).
    // For a 440 Hz sine at 48 kHz with amplitude ~0.125..1.0, max sample-to-sample step is 2*pi*440/48000 ~= 0.0576.
    let boundary = 96_000usize;
    let mut max_jump = 0.0f32;
    for f in (boundary - 128)..(boundary + 128) {
        let dl = (samples[f * 2] - samples[(f - 1) * 2]).abs();
        let dr = (samples[f * 2 + 1] - samples[(f - 1) * 2 + 1]).abs();
        max_jump = max_jump.max(dl).max(dr);
    }
    assert!(
        max_jump < 0.08,
        "gapless splice discontinuity detected: max sample jump = {max_jump:.4}"
    );
}
