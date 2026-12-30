use std::fs;
use std::io::Cursor;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::AtomicBool;

use aether_db::Db;
use aether_db::repo::{artworks, media_files, roots, tracks};
use aether_domain::{
    AudioFormat, RootLocation, ScanMode, ScanTicket, TrackQuery, TrackScope, TrackSort,
};
use aether_library::{ScanConfig, Scanner};
use image::{ImageFormat, Rgb, RgbImage};
use lofty::config::WriteOptions;
use lofty::picture::{MimeType, Picture, PictureType};
use lofty::prelude::{Accessor, TagExt};
use lofty::tag::{Tag, TagType};
use tempfile::tempdir;

/// Minimal valid FLAC file: `fLaC` magic + last STREAMINFO block (44.1 kHz, 2 ch, 16-bit, 16 samples).
fn minimal_flac_bytes() -> Vec<u8> {
    let mut b = Vec::new();
    b.extend_from_slice(b"fLaC");
    // Block header: last-metadata-block=1, type=0 (STREAMINFO), length=34
    b.push(0x80);
    b.extend_from_slice(&[0x00, 0x00, 0x22]);
    // min_block_size=4096, max_block_size=4096
    b.extend_from_slice(&4096u16.to_be_bytes());
    b.extend_from_slice(&4096u16.to_be_bytes());
    // min_frame_size=0, max_frame_size=0
    b.extend_from_slice(&[0u8; 6]);
    // 20-bit sample_rate (44100=0x0AC44), 3-bit (channels-1=1), 5-bit (bps-1=15=0x0F), 36-bit total_samples (44100*3 = 132300)
    let sr: u64 = 44_100;
    let ch_minus_1: u64 = 1;
    let bps_minus_1: u64 = 15;
    let total_samples: u64 = 44_100 * 3;
    let packed: u64 = (sr << 44) | (ch_minus_1 << 41) | (bps_minus_1 << 36) | total_samples;
    b.extend_from_slice(&packed.to_be_bytes());
    // 16-byte MD5 signature (zeros)
    b.extend_from_slice(&[0u8; 16]);
    b
}

/// Minimal valid MP3 frame (MPEG1 Layer III, 128 kbps, 44.1 kHz, Stereo = 417 bytes/frame x 10 frames).
fn minimal_mp3_bytes() -> Vec<u8> {
    let mut frame = vec![0u8; 417];
    frame[0] = 0xFF;
    frame[1] = 0xFB;
    frame[2] = 0x90;
    frame[3] = 0x00;
    let mut out = Vec::with_capacity(417 * 20);
    for _ in 0..20 {
        out.extend_from_slice(&frame);
    }
    out
}

fn minimal_png_cover(r: u8, g: u8, b: u8) -> Vec<u8> {
    let img = RgbImage::from_pixel(32, 32, Rgb([r, g, b]));
    let mut cursor = Cursor::new(Vec::new());
    img.write_to(&mut cursor, ImageFormat::Png)
        .expect("encode png");
    cursor.into_inner()
}

fn write_tagged_flac(
    path: &Path,
    title: &str,
    artist: &str,
    album: &str,
    cover_png: Option<&[u8]>,
) {
    fs::write(path, minimal_flac_bytes()).expect("write flac");
    let mut tag = Tag::new(TagType::VorbisComments);
    tag.set_title(title.to_string());
    tag.set_artist(artist.to_string());
    tag.set_album(album.to_string());
    if let Some(png) = cover_png {
        tag.push_picture(
            Picture::unchecked(png.to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
    }
    tag.save_to_path(path, WriteOptions::default())
        .expect("save flac tag");
}

fn write_tagged_mp3(path: &Path, title: &str, artist: &str, album: &str, cover_png: Option<&[u8]>) {
    fs::write(path, minimal_mp3_bytes()).expect("write mp3");
    let mut tag = Tag::new(TagType::Id3v2);
    tag.set_title(title.to_string());
    tag.set_artist(artist.to_string());
    tag.set_album(album.to_string());
    if let Some(png) = cover_png {
        tag.push_picture(
            Picture::unchecked(png.to_vec())
                .pic_type(PictureType::CoverFront)
                .mime_type(MimeType::Png)
                .build(),
        );
    }
    tag.save_to_path(path, WriteOptions::default())
        .expect("save mp3 tag");
}

#[test]
fn scanner_handles_corrupt_misnamed_flac_duplicates_artwork_dedup_and_moves() {
    let dir = tempdir().expect("tempdir");
    let music = dir.path().join("music");
    let cache = dir.path().join("cache");
    fs::create_dir_all(&music).expect("mkdir music");

    let shared_cover = minimal_png_cover(40, 120, 220);

    // 1. Duplicate song in BOTH .mp3 and .flac (sharing the same album cover).
    write_tagged_mp3(
        &music.join("01_numb.mp3"),
        "Numb",
        "Linkin Park",
        "Meteora",
        Some(&shared_cover),
    );
    write_tagged_flac(
        &music.join("01_numb.flac"),
        "Numb",
        "Linkin Park",
        "Meteora",
        Some(&shared_cover),
    );

    // 2. Second track sharing the EXACT same cover -> must deduplicate to 1 artwork row.
    write_tagged_flac(
        &music.join("02_faint.flac"),
        "Faint",
        "Linkin Park",
        "Meteora",
        Some(&shared_cover),
    );

    // 3. Misnamed file: actual FLAC bytes saved with `.mp3` extension -> must be detected as FLAC!
    write_tagged_flac(
        &music.join("03_misnamed.mp3"),
        "Breaking the Habit",
        "Linkin Park",
        "Meteora",
        Some(&shared_cover),
    );

    // 4. Corrupt file -> must increment `failed`, never halt or crash the scan.
    fs::write(
        music.join("99_corrupt.flac"),
        b"garbage not a valid flac stream",
    )
    .expect("write corrupt");

    let db = Db::open(dir.path().join("lib.db")).expect("open db");
    let root_id = db
        .writer()
        .exec({
            let p = music.to_string_lossy().to_string();
            move |tx| {
                roots::add(
                    tx,
                    &RootLocation {
                        path: p,
                        bookmark: None,
                    },
                )
            }
        })
        .expect("add root");

    let cfg = ScanConfig {
        cache_dir: cache.clone(),
        mode: ScanMode::Incremental,
        threads: Some(2),
        ticket: ScanTicket(1),
    };

    let s1 = Scanner::scan_root(
        &db,
        root_id,
        music.clone(),
        &cfg,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .expect("initial scan");
    assert_eq!(s1.walked, 5);
    assert_eq!(s1.added, 4);
    assert_eq!(s1.failed, 1);

    // Verify DoD:
    // - 3 unique tracks ("Numb" deduplicated across .mp3 + .flac, "Faint", "Breaking the Habit")
    // - 1 deduplicated artwork row with both 96px and 512px thumbnails generated on disk
    // - "Numb" selects .flac as best file and exposes FLAC format badge
    // - misnamed .mp3 containing FLAC is stored with file_ext="flac", is_lossless=true
    let numb_id = db
        .readers()
        .read(|conn| {
            assert_eq!(tracks::count_library(conn)?, 3);
            assert_eq!(artworks::count(conn)?, 1);

            let ids = tracks::open_list_ids(
                conn,
                &TrackQuery {
                    scope: TrackScope::Library,
                    sort: TrackSort::Title,
                    filter: None,
                },
            )?;
            let rows = tracks::fetch_rows_by_ids(conn, &ids)?;

            let numb = rows.iter().find(|r| r.title == "Numb").expect("Numb row");
            let numb_badge = numb.format_badge.as_ref().expect("Numb badge");
            assert_eq!(numb_badge.format, AudioFormat::Flac);
            assert_eq!(numb_badge.file_ext, "flac");
            assert!(numb_badge.is_lossless);
            let numb_files = media_files::list_for_track(conn, numb.id)?;
            assert_eq!(
                numb_files.len(),
                2,
                "Numb should link both .flac and .mp3 media_files"
            );
            assert_eq!(numb_files[0].file_ext, "flac");

            let misnamed = rows
                .iter()
                .find(|r| r.title == "Breaking the Habit")
                .expect("misnamed row");
            let misnamed_badge = misnamed.format_badge.as_ref().expect("misnamed badge");
            assert_eq!(misnamed_badge.format, AudioFormat::Flac);
            assert_eq!(misnamed_badge.file_ext, "flac");
            assert!(misnamed_badge.is_lossless);

            // Check thumbnail file actually exists in cache_dir.
            let thumb = numb.artwork_thumb.as_ref().expect("artwork thumb");
            assert!(
                cache.join(thumb).exists(),
                "96px thumbnail must exist on disk"
            );

            Ok(numb.id)
        })
        .expect("verify initial scan");

    // 5. Incremental re-scan with no changes -> 4 unchanged (corrupt file wasn't stored, retried & failed=1)
    let s2 = Scanner::scan_root(
        &db,
        root_id,
        music.clone(),
        &cfg,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .expect("rescan");
    assert_eq!(s2.unchanged, 4);
    assert_eq!(s2.added, 0);
    assert_eq!(s2.failed, 1);

    // 6. Move `02_faint.flac` into a subdirectory -> detected as moved via partial hash (no re-add).
    let sub = music.join("Moved");
    fs::create_dir_all(&sub).expect("mkdir Moved");
    fs::rename(
        music.join("02_faint.flac"),
        sub.join("02_faint_renamed.flac"),
    )
    .expect("move");

    let s3 = Scanner::scan_root(
        &db,
        root_id,
        music,
        &cfg,
        Arc::new(AtomicBool::new(false)),
        |_| {},
    )
    .expect("scan after move");
    assert_eq!(s3.moved, 1);
    assert_eq!(s3.added, 0);
    assert_eq!(s3.removed, 0);

    // Numb track ID must still be intact.
    db.readers()
        .read(|conn| {
            assert_eq!(tracks::count_library(conn)?, 3);
            let details = tracks::get_details(conn, numb_id)?;
            assert_eq!(details.row.title, "Numb");
            Ok(())
        })
        .expect("post-move verify");

    db.shutdown().expect("shutdown");
}
