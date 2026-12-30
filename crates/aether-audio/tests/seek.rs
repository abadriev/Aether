use std::path::PathBuf;

use aether_audio::decode::TrackDecoder;
use aether_audio::decode::symphonia::SymphoniaTrackDecoder;
use aether_audio::{DefaultSourceOpener, SourceOpener, SourceSpec};

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn seek_accuracy_within_50ms_across_flac_and_mp3() {
    let opener = DefaultSourceOpener;
    for name in ["sine_16_44.flac", "sine.mp3", "sine.wav"] {
        let path = fixtures_dir().join(name);
        let src = opener.open(&SourceSpec::File(path)).expect("open");
        let mut dec = SymphoniaTrackDecoder::open(src).expect("decoder");
        let sr = dec.info().sample_rate;

        let target_ms = 1000u64;
        let landed = dec.seek_ms(target_ms).expect("seek");
        let err_ms = landed.abs_diff(target_ms);
        assert!(
            err_ms <= 50,
            "{name}: seek landed at {landed} ms (error {err_ms} ms > 50 ms)"
        );

        let mut rest = Vec::new();
        while dec.next_packet(&mut rest).expect("decode") > 0 {}
        let remaining_ms = ((rest.len() / 2) as u64 * 1000) / u64::from(sr);
        let rem_err = remaining_ms.abs_diff(1000);
        assert!(
            rem_err <= 80,
            "{name}: expected ~1000 ms remaining after seek, got {remaining_ms} ms"
        );
    }
}
