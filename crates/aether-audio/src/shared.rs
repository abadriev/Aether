use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

/// Lock-free atomic state shared between the real-time audio callback and decoder/controller threads.
/// Never allocates, never blocks, never drops heap objects on the RT thread.
pub struct RtShared {
    /// Target playback state requested by controller (`true` = playing, `false` = paused/muted).
    pub playing: AtomicBool,
    /// Perceptual volume curve output in `0.0..=1.0`, stored as `f32::to_bits()`.
    volume_bits: AtomicU32,
    /// Current smoothed RT fade/pause envelope gain in `0.0..=1.0`, stored as `f32::to_bits()`.
    fade_bits: AtomicU32,
    /// Flush handshake: decoder sets `true`; RT callback drains ring and clears to `false`.
    pub flush_requested: AtomicBool,
    /// Monotonic count of stereo frames actually consumed from the ring buffer by the RT callback.
    pub frames_played: AtomicU64,
    /// Number of callbacks that observed an empty ring while `playing` was true and stream not EOF.
    pub underruns: AtomicU64,
    /// Set by decoder once all samples of the active stream(s) have been pushed into the ring.
    pub stream_eof: AtomicBool,
    /// Set by RT callback once `stream_eof` is true and ring buffer has drained completely.
    pub playback_drained: AtomicBool,
    /// Sample rate of the active output device (used for 8 ms pause/resume ramp calculation).
    pub output_sample_rate: AtomicU32,
}

impl RtShared {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            playing: AtomicBool::new(false),
            volume_bits: AtomicU32::new(1.0f32.to_bits()),
            fade_bits: AtomicU32::new(0.0f32.to_bits()),
            flush_requested: AtomicBool::new(false),
            frames_played: AtomicU64::new(0),
            underruns: AtomicU64::new(0),
            stream_eof: AtomicBool::new(false),
            playback_drained: AtomicBool::new(false),
            output_sample_rate: AtomicU32::new(sample_rate.max(8000)),
        }
    }

    pub fn volume(&self) -> f32 {
        f32::from_bits(self.volume_bits.load(Ordering::Relaxed))
    }

    /// Maps linear slider `0.0..=1.0` to perceptual loudness curve (cubic/dB-like; 1.0 stays exact 1.0).
    pub fn set_volume_linear(&self, linear: f32) {
        let clamped = linear.clamp(0.0, 1.0);
        let gain = if clamped <= 0.0 {
            0.0
        } else if (clamped - 1.0).abs() < f32::EPSILON {
            1.0
        } else {
            // Smooth perceptual curve (~-60 dB at 0.01, exact 1.0 at 1.0).
            clamped * clamped * clamped
        };
        self.volume_bits.store(gain.to_bits(), Ordering::Relaxed);
    }

    /// Sets exact linear gain directly (used when unity 1.0 must be preserved without curve distortion).
    pub fn set_gain_raw(&self, gain: f32) {
        self.volume_bits
            .store(gain.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    pub fn fade_gain(&self) -> f32 {
        f32::from_bits(self.fade_bits.load(Ordering::Relaxed))
    }

    pub fn set_fade_gain(&self, g: f32) {
        self.fade_bits
            .store(g.clamp(0.0, 1.0).to_bits(), Ordering::Relaxed);
    }

    /// Resets playback progress counters on fresh load or seek.
    pub fn reset_stream_flags(&self, instant_unity_fade: bool) {
        self.frames_played.store(0, Ordering::Release);
        self.stream_eof.store(false, Ordering::Release);
        self.playback_drained.store(false, Ordering::Release);
        if instant_unity_fade {
            self.set_fade_gain(1.0);
        }
    }
}
