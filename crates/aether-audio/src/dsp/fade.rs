/// Applies a short linear fade-out over the last `fade_frames` stereo frames of `samples`.
pub fn apply_tail_fade_out(samples: &mut [f32], fade_frames: usize) {
    let total_frames = samples.len() / 2;
    let n = fade_frames.min(total_frames);
    if n == 0 {
        return;
    }
    let start_frame = total_frames - n;
    for i in 0..n {
        let g = 1.0 - ((i + 1) as f32 / n as f32);
        let idx = (start_frame + i) * 2;
        samples[idx] *= g;
        samples[idx + 1] *= g;
    }
}

/// Crossfades `outgoing` (tail before wrap) into `incoming` (head after wrap) in-place on `incoming`.
pub fn crossfade_splice(outgoing: &[f32], incoming: &mut [f32]) {
    let frames = (outgoing.len() / 2).min(incoming.len() / 2);
    if frames == 0 {
        return;
    }
    for i in 0..frames {
        let t = (i as f32 + 0.5) / frames as f32;
        // Equal-power / smooth raised-cosine crossfade avoids amplitude dip or click at splice.
        let fade_in = 0.5 - 0.5 * (std::f32::consts::PI * t).cos();
        let fade_out = 1.0 - fade_in;
        let idx = i * 2;
        incoming[idx] = outgoing[idx] * fade_out + incoming[idx] * fade_in;
        incoming[idx + 1] = outgoing[idx + 1] * fade_out + incoming[idx + 1] * fade_in;
    }
}
