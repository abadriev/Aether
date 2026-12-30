use std::fs::File;
use std::io::Read;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;

use aether_domain::canonical_ext;
use lofty::file::{AudioFile, FileType, TaggedFileExt};
use lofty::prelude::{Accessor, ItemKey};
use lofty::probe::Probe;

use crate::diff::compute_partial_hash;
use crate::walk::WalkedFile;

#[derive(Debug, Clone)]
pub struct ExtractedPicture {
    pub mime: String,
    pub data: Vec<u8>,
}

#[derive(Debug, Clone)]
pub struct ScannedFile {
    pub rel_path: String,
    pub size_bytes: u64,
    pub mtime_ns: i64,
    pub partial_hash: Vec<u8>,
    pub title: String,
    pub artist_display: String,
    pub artists: Vec<String>,
    pub album: Option<String>,
    pub album_artist: Option<String>,
    pub track_no: Option<u32>,
    pub disc_no: Option<u32>,
    pub year: Option<i32>,
    pub genre: Option<String>,
    pub isrc: Option<String>,
    pub duration_ms: u32,
    pub replaygain_track_db: Option<f32>,
    pub replaygain_album_db: Option<f32>,
    pub file_ext: String,
    pub codec: String,
    pub container: Option<String>,
    pub sample_rate: Option<u32>,
    pub channels: Option<u8>,
    pub bit_depth: Option<u8>,
    pub bitrate_kbps: Option<u16>,
    pub picture: Option<ExtractedPicture>,
}

/// Safely probes an audio file inside `catch_unwind`, detecting the real format from magic bytes
/// (ignoring misnamed extensions) so corrupt or mismatched files never abort a scan.
pub fn probe_file(walked: &WalkedFile) -> Result<ScannedFile, String> {
    match catch_unwind(AssertUnwindSafe(|| probe_inner(walked))) {
        Ok(res) => res,
        Err(_) => Err(format!("panic while probing {}", walked.rel_path)),
    }
}

fn probe_inner(walked: &WalkedFile) -> Result<ScannedFile, String> {
    let path = &walked.abs_path;
    let partial_hash = compute_partial_hash(path, walked.size_bytes)
        .map_err(|e| format!("failed to hash {}: {e}", walked.rel_path))?;

    // Sniff leading bytes first so WebM/Matroska and ALAC/MP4 can be classified accurately.
    let mut header = [0u8; 4096];
    let head_len = {
        let mut f = File::open(path).map_err(|e| format!("open failed: {e}"))?;
        f.read(&mut header)
            .map_err(|e| format!("read failed: {e}"))?
    };
    let head = &header[..head_len];

    // EBML header (WebM / Matroska): lofty does not parse Matroska natively; recognize cleanly.
    if head.len() >= 4 && head[0..4] == [0x1A, 0x45, 0xDF, 0xA3] {
        let codec = if contains_subslice(head, b"A_OPUS") {
            "opus"
        } else if contains_subslice(head, b"A_VORBIS") {
            "vorbis"
        } else if contains_subslice(head, b"A_FLAC") {
            "flac"
        } else if contains_subslice(head, b"A_AAC") {
            "aac"
        } else {
            "opus"
        };
        let container = if contains_subslice(head, b"webm") {
            "webm"
        } else {
            "matroska"
        };
        let file_ext = canonical_ext(Some(container), codec).to_string();
        return Ok(ScannedFile {
            rel_path: walked.rel_path.clone(),
            size_bytes: walked.size_bytes,
            mtime_ns: walked.mtime_ns,
            partial_hash,
            title: fallback_title(path),
            artist_display: "Unknown Artist".to_string(),
            artists: vec!["Unknown Artist".to_string()],
            album: None,
            album_artist: None,
            track_no: None,
            disc_no: None,
            year: None,
            genre: None,
            isrc: None,
            duration_ms: 0,
            replaygain_track_db: None,
            replaygain_album_db: None,
            file_ext,
            codec: codec.to_string(),
            container: Some(container.to_string()),
            sample_rate: None,
            channels: None,
            bit_depth: None,
            bitrate_kbps: None,
            picture: None,
        });
    }

    // Use content-based magic byte probing so renamed files (e.g. FLAC named .mp3) are detected honestly.
    let probe = Probe::open(path)
        .map_err(|e| format!("probe open failed: {e}"))?
        .guess_file_type()
        .map_err(|e| format!("format guess failed: {e}"))?;

    let detected_type = probe
        .file_type()
        .ok_or_else(|| "unknown audio format".to_string())?;
    let tagged = probe
        .read()
        .map_err(|e| format!("metadata/header decode failed: {e}"))?;

    let props = tagged.properties();
    let duration_ms = props.duration().as_millis().min(u32::MAX as u128) as u32;
    let sample_rate = props.sample_rate();
    let channels = props.channels();
    let bit_depth = props.bit_depth();
    let bitrate_kbps = props.audio_bitrate().map(|b| b.min(u16::MAX as u32) as u16);

    let (container, codec) = classify_format(detected_type, bit_depth, head);
    let file_ext = canonical_ext(Some(container), codec).to_string();

    let tag = tagged.primary_tag().or_else(|| tagged.first_tag());
    let title = tag
        .and_then(|t| t.title().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| fallback_title(path));

    let artist_display = tag
        .and_then(|t| t.artist().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Unknown Artist".to_string());

    let artists = split_artists(&artist_display);
    let album = tag
        .and_then(|t| t.album().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty());
    let album_artist = tag
        .and_then(|t| {
            t.get_string(ItemKey::AlbumArtist)
                .map(|s| s.trim().to_string())
        })
        .filter(|s| !s.is_empty());
    let track_no = tag.and_then(|t| t.track());
    let disc_no = tag.and_then(|t| t.disk());
    let year = tag.and_then(|t| t.date()).map(|d| i32::from(d.year));
    let genre = tag
        .and_then(|t| t.genre().map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty());
    let isrc = tag
        .and_then(|t| t.get_string(ItemKey::Isrc).map(|s| s.trim().to_string()))
        .filter(|s| !s.is_empty());
    let replaygain_track_db = tag
        .and_then(|t| t.get_string(ItemKey::ReplayGainTrackGain))
        .and_then(parse_db);
    let replaygain_album_db = tag
        .and_then(|t| t.get_string(ItemKey::ReplayGainAlbumGain))
        .and_then(parse_db);

    let picture = tag.and_then(|t| {
        t.pictures().first().map(|p| ExtractedPicture {
            mime: p
                .mime_type()
                .map(|m| m.as_str().to_string())
                .unwrap_or_else(|| "image/jpeg".to_string()),
            data: p.data().to_vec(),
        })
    });

    Ok(ScannedFile {
        rel_path: walked.rel_path.clone(),
        size_bytes: walked.size_bytes,
        mtime_ns: walked.mtime_ns,
        partial_hash,
        title,
        artist_display,
        artists,
        album,
        album_artist,
        track_no,
        disc_no,
        year,
        genre,
        isrc,
        duration_ms,
        replaygain_track_db,
        replaygain_album_db,
        file_ext,
        codec: codec.to_string(),
        container: Some(container.to_string()),
        sample_rate,
        channels,
        bit_depth,
        bitrate_kbps,
        picture,
    })
}

fn classify_format(
    ft: FileType,
    bit_depth: Option<u8>,
    head: &[u8],
) -> (&'static str, &'static str) {
    match ft {
        FileType::Flac => ("flac", "flac"),
        FileType::Mpeg => ("mp3", "mp3"),
        FileType::Wav => ("wav", "wav"),
        FileType::Aiff => ("aiff", "aiff"),
        FileType::Vorbis => ("ogg", "vorbis"),
        FileType::Opus => ("ogg", "opus"),
        FileType::Aac => ("aac", "aac"),
        FileType::Mp4 => {
            if bit_depth.is_some() || contains_subslice(head, b"alac") {
                ("isomp4", "alac")
            } else {
                ("isomp4", "aac")
            }
        }
        _ => ("unknown", "unknown"),
    }
}

fn fallback_title(path: &Path) -> String {
    path.file_stem()
        .and_then(|s| s.to_str())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "Untitled".to_string())
}

fn split_artists(display: &str) -> Vec<String> {
    let mut out = Vec::new();
    for part in display.split([';', '/']) {
        let trimmed = part.trim();
        if !trimmed.is_empty()
            && !out
                .iter()
                .any(|existing: &String| existing.eq_ignore_ascii_case(trimmed))
        {
            out.push(trimmed.to_string());
        }
    }
    if out.is_empty() {
        out.push("Unknown Artist".to_string());
    }
    out
}

fn parse_db(raw: &str) -> Option<f32> {
    let cleaned = raw
        .trim()
        .trim_end_matches("dB")
        .trim_end_matches("db")
        .trim();
    let v = cleaned.parse::<f32>().ok()?;
    if v.is_finite() && (-60.0..=60.0).contains(&v) {
        Some(v)
    } else {
        None
    }
}

fn contains_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}
