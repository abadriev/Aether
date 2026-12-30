use std::sync::atomic::Ordering;

use rtrb::Consumer;

use crate::shared::RtShared;

/// Real-time safe audio callback drain function.
///
/// Guarantees:
/// - Zero heap allocations (`assert_no_alloc`-verified in tests)
/// - Zero mutex locks or channel sends
/// - Handles atomic flush protocol (`flush_requested` -> drain ring -> clear flag)
/// - Applies smooth ~8 ms fade-out on pause and fade-in on resume without waiting for the ring
/// - Preserves bit-exact samples when `volume == 1.0` and `fade == 1.0`
pub fn drain_rt_callback(
    consumer: &mut Consumer<f32>,
    shared: &RtShared,
    out: &mut [f32],
    channels: usize,
) {
    if channels == 0 || out.is_empty() {
        return;
    }

    // 1. Atomic flush handshake requested by decoder (seek or responsive DSP update).
    if shared.flush_requested.load(Ordering::Acquire) {
        let avail = consumer.slots();
        if avail > 0
            && let Ok(chunk) = consumer.read_chunk(avail)
        {
            chunk.commit_all();
        }
        shared.flush_requested.store(false, Ordering::Release);
        out.fill(0.0);
        return;
    }

    let target_playing = shared.playing.load(Ordering::Acquire);
    let mut fade = shared.fade_gain();
    let vol = shared.volume();
    let sr = shared.output_sample_rate.load(Ordering::Relaxed).max(8000) as f32;
    // 8 ms fade ramp step per frame.
    let fade_step = 1.0 / (sr * 0.008).max(1.0);

    // If paused and fade-out already reached silence, output silence without consuming the ring.
    if !target_playing && fade <= 0.0 {
        out.fill(0.0);
        return;
    }

    let total_frames = out.len() / channels;
    // Ring stores interleaved stereo (2 ch) samples.
    let ring_ch = 2usize;
    let needed_ring_samples = total_frames * ring_ch;
    let avail_samples = consumer.slots();
    let readable_samples = avail_samples.min(needed_ring_samples);
    let readable_frames = readable_samples / ring_ch;

    let mut frames_consumed: u64 = 0;

    if readable_frames > 0
        && let Ok(chunk) = consumer.read_chunk(readable_frames * ring_ch)
    {
        let (first, second) = chunk.as_slices();
        let mut frame_idx = 0usize;
        let mut ring_idx = 0usize;
        let first_len = first.len();

        while frame_idx < readable_frames {
            let l = if ring_idx < first_len {
                first[ring_idx]
            } else {
                second[ring_idx - first_len]
            };
            let r = if ring_idx + 1 < first_len {
                first[ring_idx + 1]
            } else {
                second[ring_idx + 1 - first_len]
            };
            ring_idx += ring_ch;

            if target_playing {
                if fade < 1.0 {
                    fade = (fade + fade_step).min(1.0);
                }
            } else if fade > 0.0 {
                fade = (fade - fade_step).max(0.0);
            }

            let gain = vol * fade;
            let base = frame_idx * channels;
            if gain == 1.0 {
                write_frame(&mut out[base..base + channels], l, r);
            } else {
                write_frame(&mut out[base..base + channels], l * gain, r * gain);
            }
            frame_idx += 1;
        }
        chunk.commit_all();
        frames_consumed = readable_frames as u64;
    }

    // Fill any remaining output frames with silence.
    if readable_frames < total_frames {
        out[readable_frames * channels..].fill(0.0);
        if target_playing {
            if shared.stream_eof.load(Ordering::Acquire) {
                if consumer.slots() < ring_ch {
                    shared.playback_drained.store(true, Ordering::Release);
                }
            } else {
                shared.underruns.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    shared.set_fade_gain(fade);
    if frames_consumed > 0 {
        shared
            .frames_played
            .fetch_add(frames_consumed, Ordering::Release);
    }
}

#[inline(always)]
fn write_frame(dst: &mut [f32], l: f32, r: f32) {
    match dst.len() {
        1 => dst[0] = 0.5 * (l + r),
        2 => {
            dst[0] = l;
            dst[1] = r;
        }
        _ => {
            dst[0] = l;
            dst[1] = r;
            for s in &mut dst[2..] {
                *s = 0.0;
            }
        }
    }
}
