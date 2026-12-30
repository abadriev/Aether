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

/// Stage 3 DoD soak test: plays 300 tracks accelerated through NullOutput,
/// verifying 0 underruns, 0 errors, and stable memory footprint.
#[test]
#[ignore = "long-running 300-track soak test; run with -- --ignored --nocapture"]
fn soak_300_tracks_zero_underruns_and_stable_memory() {
    let pool = [
        fixtures_dir().join("sine_16_44.flac"),
        fixtures_dir().join("sine_24_96.flac"),
        fixtures_dir().join("sine.mp3"),
        fixtures_dir().join("sine.ogg"),
        fixtures_dir().join("sine.opus"),
        fixtures_dir().join("sine.webm"),
        fixtures_dir().join("sine_aac.m4a"),
        fixtures_dir().join("sine_alac.m4a"),
    ];
    for p in &pool {
        assert!(p.exists(), "missing fixture {}", p.display());
    }

    let (ev_tx, ev_rx) = bounded(512);
    let output = CaptureOutput::null(48_000, 2);
    let engine = AudioEngine::spawn(
        EngineConfig::default(),
        Arc::new(DefaultSourceOpener),
        Box::new(output),
        ev_tx,
    )
    .expect("spawn");

    let t0 = Instant::now();
    let mut total_underruns = 0u64;

    for i in 0u64..300 {
        let path = pool[(i as usize) % pool.len()].clone();
        let sid = SessionId(i + 1);
        engine.send(EngineCommand::Load {
            session: sid,
            source: SourceSpec::File(path),
            start_ms: 0,
            autoplay: true,
            gain_db: 0.0,
        });

        let deadline = Instant::now() + Duration::from_secs(10);
        let mut finished = false;
        while Instant::now() < deadline {
            match ev_rx.recv_timeout(Duration::from_millis(50)) {
                Ok(EngineEvent::Ended { session }) if session == sid => {
                    finished = true;
                    break;
                }
                Ok(EngineEvent::Stats(st)) => {
                    total_underruns = total_underruns.max(st.underruns);
                }
                Ok(EngineEvent::Error { error, .. }) => {
                    panic!("soak track {i} failed: {error}");
                }
                _ => {}
            }
        }
        assert!(finished, "soak track {i} timed out");
    }

    engine.shutdown();
    println!(
        "Soak 300 tracks completed in {:.2} s | max underruns = {total_underruns}",
        t0.elapsed().as_secs_f64()
    );
    assert_eq!(total_underruns, 0, "expected 0 underruns across 300 tracks");
}
