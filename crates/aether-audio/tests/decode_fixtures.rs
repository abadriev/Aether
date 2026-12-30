use std::path::PathBuf;

use aether_audio::decode_file_raw;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

#[test]
fn all_fixture_formats_decode_cleanly_to_440hz_stereo() {
    let files = [
        ("sine_16_44.flac", 44_100u32),
        ("sine_24_96.flac", 96_000),
        ("sine_alac.m4a", 44_100),
        ("sine_aac.m4a", 44_100),
        ("sine.mp3", 44_100),
        ("sine.wav", 44_100),
        ("sine.ogg", 48_000),
        ("sine.opus", 48_000),
        ("sine.webm", 48_000),
    ];

    for (name, expected_sr) in files {
        let path = fixtures_dir().join(name);
        assert!(
            path.exists(),
            "missing fixture {} — run tools/make-fixtures.ps1",
            path.display()
        );
        let (fmt, samples) =
            decode_file_raw(&path).unwrap_or_else(|e| panic!("failed decoding {name}: {e}"));
        assert_eq!(fmt.sample_rate, expected_sr, "{name} sample rate mismatch");
        assert_eq!(fmt.channels, 2, "{name} must decode to stereo");

        let frames = samples.len() / 2;
        let dur_s = frames as f64 / f64::from(fmt.sample_rate);
        assert!(
            (1.85..=2.20).contains(&dur_s),
            "{name} unexpected duration {dur_s:.3} s"
        );
        assert!(
            samples.iter().all(|s| s.is_finite()),
            "{name} produced non-finite samples"
        );

        // Estimate fundamental frequency in the steady middle half via positive zero-crossings.
        let mid_start = (frames / 4) * 2;
        let mid_end = (frames * 3 / 4) * 2;
        let mut crossings = 0usize;
        let mut prev = samples[mid_start];
        for frame in samples[mid_start + 2..mid_end].as_chunks::<2>().0 {
            let cur = frame[0];
            if prev <= 0.0 && cur > 0.0 {
                crossings += 1;
            }
            prev = cur;
        }
        let window_s = ((mid_end - mid_start) / 2) as f64 / f64::from(fmt.sample_rate);
        let est_hz = crossings as f64 / window_s;
        assert!(
            (430.0..=450.0).contains(&est_hz),
            "{name} expected ~440 Hz sine, measured {est_hz:.2} Hz"
        );
    }
}
