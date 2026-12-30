use serde::{Deserialize, Serialize};

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AudioFormat {
    Flac = 0,
    Alac = 1,
    Wav = 2,
    Aiff = 3,
    Opus = 4,
    Aac = 5,
    Vorbis = 6,
    Mp3 = 7,
    Unknown = 255,
}

impl AudioFormat {
    pub const fn is_lossless(self) -> bool {
        matches!(self, Self::Flac | Self::Alac | Self::Wav | Self::Aiff)
    }

    pub const fn display_label(self) -> &'static str {
        match self {
            Self::Flac => "FLAC",
            Self::Alac => "ALAC",
            Self::Wav => "WAV",
            Self::Aiff => "AIFF",
            Self::Opus => "OPUS",
            Self::Aac => "AAC",
            Self::Vorbis => "OGG",
            Self::Mp3 => "MP3",
            Self::Unknown => "AUDIO",
        }
    }

    pub fn from_codec(codec: &str) -> Self {
        match codec.trim().to_ascii_lowercase().as_str() {
            "flac" => Self::Flac,
            "alac" => Self::Alac,
            "wav" | "pcm" | "pcm_s16le" | "pcm_s24le" | "pcm_s32le" | "pcm_f32le" => Self::Wav,
            "aiff" | "aif" | "pcm_s16be" | "pcm_s24be" => Self::Aiff,
            "opus" => Self::Opus,
            "aac" | "mp4a" => Self::Aac,
            "vorbis" | "ogg" => Self::Vorbis,
            "mp3" | "mpeg" | "mp3float" => Self::Mp3,
            _ => Self::Unknown,
        }
    }
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum QualityTier {
    LowLossy = 0,
    StandardLossy = 1,
    HighLossy = 2,
    Lossless = 3,
}

#[repr(u8)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FormatPreference {
    #[default]
    PreferFlacLossless = 0,
    BalancedLossy = 1,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormatBadge {
    pub format: AudioFormat,
    pub file_ext: String,
    pub is_lossless: bool,
    pub bit_depth: Option<u8>,
    pub sample_rate_hz: Option<u32>,
    pub bitrate_kbps: Option<u16>,
}

/// Supported file extensions for local library scanning (lowercase, no leading dot).
pub const SUPPORTED_EXTENSIONS: &[&str] = &[
    "flac", "mp3", "wav", "aiff", "aif", "ogg", "oga", "opus", "m4a", "mp4", "aac", "webm", "mka",
];

pub fn is_supported_extension(ext: &str) -> bool {
    let lower = ext.trim_start_matches('.').to_ascii_lowercase();
    SUPPORTED_EXTENSIONS.contains(&lower.as_str())
}

/// Canonical file extension derived from verified `(container, codec)` rather than URL suffixes.
pub fn canonical_ext(container: Option<&str>, codec: &str) -> &'static str {
    let fmt = AudioFormat::from_codec(codec);
    let cont = container.map(str::to_ascii_lowercase);
    match fmt {
        AudioFormat::Flac => "flac",
        AudioFormat::Alac => "m4a",
        AudioFormat::Wav => "wav",
        AudioFormat::Aiff => "aiff",
        AudioFormat::Mp3 => "mp3",
        AudioFormat::Vorbis => "ogg",
        AudioFormat::Aac => "m4a",
        AudioFormat::Opus => match cont.as_deref() {
            Some("webm" | "matroska" | "mkv" | "mka") => "webm",
            _ => "opus",
        },
        AudioFormat::Unknown => match cont.as_deref() {
            Some("flac") => "flac",
            Some("wav" | "riff") => "wav",
            Some("aiff") => "aiff",
            Some("webm") => "webm",
            Some("matroska" | "mkv" | "mka") => "mka",
            Some("mp4" | "isomp4" | "m4a") => "m4a",
            Some("ogg") => "ogg",
            Some("mp3" | "mpeg") => "mp3",
            _ => "bin",
        },
    }
}

pub fn quality_tier(format: AudioFormat, bitrate_kbps: Option<u16>) -> QualityTier {
    if format.is_lossless() {
        return QualityTier::Lossless;
    }
    let br = bitrate_kbps.unwrap_or(0);
    match format {
        AudioFormat::Opus => {
            if br >= 128 {
                QualityTier::HighLossy
            } else if br >= 96 {
                QualityTier::StandardLossy
            } else {
                QualityTier::LowLossy
            }
        }
        AudioFormat::Aac | AudioFormat::Vorbis => {
            if br >= 256 {
                QualityTier::HighLossy
            } else if br >= 128 {
                QualityTier::StandardLossy
            } else {
                QualityTier::LowLossy
            }
        }
        AudioFormat::Mp3 => {
            if br >= 320 {
                QualityTier::HighLossy
            } else if br >= 128 {
                QualityTier::StandardLossy
            } else {
                QualityTier::LowLossy
            }
        }
        _ => QualityTier::LowLossy,
    }
}

/// Deterministic quality rank stored in `media_files.quality_rank`.
/// Strictly enforces FLAC-first priority:
/// FLAC (1000+) > ALAC (900+) > WAV/AIFF (850+) > high lossy > standard/low lossy.
pub fn compute_quality_rank(
    format: AudioFormat,
    bit_depth: Option<u8>,
    sample_rate_hz: Option<u32>,
    bitrate_kbps: Option<u16>,
) -> i32 {
    let hi_res_bonus = || -> i32 {
        let depth_pts = i32::from(bit_depth.unwrap_or(16).clamp(16, 32));
        let rate_khz = (sample_rate_hz.unwrap_or(44_100) / 1000).min(384) as i32;
        (depth_pts - 16) * 2 + (rate_khz / 16)
    };

    match format {
        AudioFormat::Flac => 1000 + hi_res_bonus(),
        AudioFormat::Alac => 900 + hi_res_bonus(),
        AudioFormat::Wav | AudioFormat::Aiff => 850 + hi_res_bonus(),
        AudioFormat::Opus => {
            let br = i32::from(bitrate_kbps.unwrap_or(128).min(512));
            if br >= 128 {
                500 + (br - 128).min(99)
            } else {
                320 + br
            }
        }
        AudioFormat::Aac => {
            let br = i32::from(bitrate_kbps.unwrap_or(128).min(512));
            if br >= 256 {
                470 + ((br - 256) / 8).min(29)
            } else {
                260 + (br / 2).min(180)
            }
        }
        AudioFormat::Mp3 => {
            let br = i32::from(bitrate_kbps.unwrap_or(128).min(320));
            if br >= 320 {
                465
            } else {
                220 + (br / 2).min(160)
            }
        }
        AudioFormat::Vorbis => {
            let br = i32::from(bitrate_kbps.unwrap_or(128).min(500));
            if br >= 256 {
                460 + ((br - 256) / 10).min(25)
            } else {
                240 + (br / 2).min(160)
            }
        }
        AudioFormat::Unknown => 100,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flac_always_outranks_other_formats() {
        let flac_24_96 = compute_quality_rank(AudioFormat::Flac, Some(24), Some(96_000), None);
        let flac_16_44 = compute_quality_rank(AudioFormat::Flac, Some(16), Some(44_100), None);
        let alac_24_96 = compute_quality_rank(AudioFormat::Alac, Some(24), Some(96_000), None);
        let wav_24_96 = compute_quality_rank(AudioFormat::Wav, Some(24), Some(96_000), None);
        let opus_160 = compute_quality_rank(AudioFormat::Opus, None, Some(48_000), Some(160));
        let mp3_320 = compute_quality_rank(AudioFormat::Mp3, None, Some(44_100), Some(320));
        let aac_128 = compute_quality_rank(AudioFormat::Aac, None, Some(44_100), Some(128));
        let mp3_128 = compute_quality_rank(AudioFormat::Mp3, None, Some(44_100), Some(128));

        assert!(flac_24_96 > flac_16_44);
        assert!(flac_16_44 > alac_24_96);
        assert!(alac_24_96 > wav_24_96);
        assert!(wav_24_96 > opus_160);
        assert!(opus_160 > mp3_320);
        assert!(mp3_320 > aac_128);
        assert!(aac_128 > mp3_128);
    }

    #[test]
    fn canonical_extensions_match_containers_and_codecs() {
        assert_eq!(canonical_ext(Some("flac"), "flac"), "flac");
        assert_eq!(canonical_ext(Some("isomp4"), "alac"), "m4a");
        assert_eq!(canonical_ext(Some("webm"), "opus"), "webm");
        assert_eq!(canonical_ext(Some("ogg"), "opus"), "opus");
        assert_eq!(canonical_ext(Some("ogg"), "vorbis"), "ogg");
        assert_eq!(canonical_ext(None, "mp3"), "mp3");
        assert!(is_supported_extension("FLAC"));
        assert!(is_supported_extension(".webm"));
        assert!(!is_supported_extension("txt"));
    }
}
