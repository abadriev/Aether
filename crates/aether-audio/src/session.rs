use aether_domain::SessionId;

use crate::decode::symphonia::SymphoniaTrackDecoder;
use crate::decode::{DecodedInfo, TrackDecoder};
use crate::error::AudioResult;
use crate::source::{SourceOpener, SourceSpec};

/// RAII playback session owning one opened `MediaSource` + `FormatReader` + codec `Decoder`.
/// At most 2 sessions can exist simultaneously (`current` and `preloaded`), bounded by type.
pub struct PlaybackSession {
    pub id: SessionId,
    pub decoder: Box<dyn TrackDecoder>,
    pub info: DecodedInfo,
    pub replaygain_db: f32,
    pub source_frame: u64,
}

impl PlaybackSession {
    pub fn open(
        id: SessionId,
        spec: &SourceSpec,
        opener: &dyn SourceOpener,
        replaygain_db: f32,
    ) -> AudioResult<Self> {
        let source = opener.open(spec)?;
        let decoder = SymphoniaTrackDecoder::open(source)?;
        let info = decoder.info();
        Ok(Self {
            id,
            decoder: Box::new(decoder),
            info,
            replaygain_db,
            source_frame: 0,
        })
    }

    pub fn seek_ms(&mut self, ms: u64) -> AudioResult<u64> {
        let landed_ms = self.decoder.seek_ms(ms)?;
        self.source_frame = (landed_ms * u64::from(self.info.sample_rate)) / 1000;
        Ok(landed_ms)
    }

    pub fn position_ms(&self) -> u64 {
        let sr = u64::from(self.info.sample_rate.max(1));
        (self.source_frame * 1000) / sr
    }
}
