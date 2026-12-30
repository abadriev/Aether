#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct EngineStats {
    pub underruns: u64,
    pub ring_filled_frames: usize,
    pub ring_capacity_frames: usize,
}
