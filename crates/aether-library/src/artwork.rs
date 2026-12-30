use std::collections::HashMap;
use std::fs;
use std::io::Cursor;
use std::path::{Path, PathBuf};

use aether_db::Db;
use aether_db::repo::artworks::{self, NewArtwork};
use aether_domain::ArtworkId;
use fast_image_resize::images::Image;
use fast_image_resize::{FilterType, PixelType, ResizeAlg, ResizeOptions, Resizer};
use image::codecs::jpeg::JpegEncoder;
use parking_lot::Mutex;

use crate::probe::ExtractedPicture;

const THUMB_SMALL_PX: u32 = 96;
const THUMB_LARGE_PX: u32 = 512;

/// Content-addressed artwork store (`blake3` deduplication + 96 px & 512 px thumbnails on disk).
pub struct ArtworkStore {
    cache_dir: PathBuf,
    seen: Mutex<HashMap<[u8; 32], ArtworkId>>,
}

impl ArtworkStore {
    pub fn open(cache_dir: PathBuf, db: &Db) -> Result<Self, String> {
        fs::create_dir_all(cache_dir.join("artworks"))
            .map_err(|e| format!("create artworks dir: {e}"))?;

        let existing = db
            .readers()
            .read(artworks::list_all_hashes)
            .map_err(|e| e.to_string())?;
        let mut map = HashMap::with_capacity(existing.len());
        for (id, hash) in existing {
            if let Ok(arr) = <[u8; 32]>::try_from(hash.as_slice()) {
                map.insert(arr, id);
            }
        }
        Ok(Self {
            cache_dir,
            seen: Mutex::new(map),
        })
    }

    /// Deduplicates by `blake3` hash BEFORE decoding/resizing images, keeping scan RSS tiny.
    pub fn store_or_get(&self, db: &Db, pic: &ExtractedPicture) -> Result<ArtworkId, String> {
        let hash = *blake3::hash(&pic.data).as_bytes();
        if let Some(&id) = self.seen.lock().get(&hash) {
            return Ok(id);
        }

        let hex = hex_encode(&hash);
        let subdir = format!("artworks/{}/{}", &hex[0..2], &hex[2..4]);
        let abs_subdir = self.cache_dir.join(&subdir);
        fs::create_dir_all(&abs_subdir).map_err(|e| format!("mkdir artwork shard: {e}"))?;

        let ext = mime_to_ext(&pic.mime);
        let orig_rel = format!("{subdir}/{hex}.{ext}");
        write_atomic(&self.cache_dir.join(&orig_rel), &pic.data)?;

        let (width, height, small_rel, large_rel) = match image::load_from_memory(&pic.data) {
            Ok(dyn_img) => {
                let rgba = dyn_img.to_rgba8();
                let (w, h) = rgba.dimensions();
                let small_path = format!("{subdir}/{hex}_{THUMB_SMALL_PX}.jpg");
                let large_path = format!("{subdir}/{hex}_{THUMB_LARGE_PX}.jpg");

                let small_ok = resize_and_save_jpeg(
                    w,
                    h,
                    rgba.as_raw(),
                    THUMB_SMALL_PX,
                    84,
                    &self.cache_dir.join(&small_path),
                )
                .is_ok();
                let large_ok = resize_and_save_jpeg(
                    w,
                    h,
                    rgba.as_raw(),
                    THUMB_LARGE_PX,
                    88,
                    &self.cache_dir.join(&large_path),
                )
                .is_ok();

                (
                    Some(w),
                    Some(h),
                    small_ok.then_some(small_path),
                    large_ok.then_some(large_path),
                )
            }
            Err(err) => {
                tracing::debug!(
                    ?err,
                    "artwork image decode failed; keeping original bytes only"
                );
                (None, None, None, None)
            }
        };

        let new_art = NewArtwork {
            hash: hash.to_vec(),
            mime: pic.mime.clone(),
            width,
            height,
            original_path: orig_rel,
            thumb_small_path: small_rel,
            thumb_large_path: large_rel,
            size_bytes: pic.data.len() as u64,
        };

        let id = db
            .writer()
            .exec(move |tx| artworks::upsert_by_hash(tx, &new_art))
            .map_err(|e| e.to_string())?;

        self.seen.lock().insert(hash, id);
        Ok(id)
    }
}

fn resize_and_save_jpeg(
    src_w: u32,
    src_h: u32,
    rgba_bytes: &[u8],
    max_side: u32,
    quality: u8,
    dest: &Path,
) -> Result<(), String> {
    if src_w == 0 || src_h == 0 {
        return Err("empty image dimensions".to_string());
    }
    let (dst_w, dst_h) = fit_dimensions(src_w, src_h, max_side);
    let src_img = Image::from_vec_u8(src_w, src_h, rgba_bytes.to_vec(), PixelType::U8x4)
        .map_err(|e| format!("src image: {e}"))?;
    let mut dst_img = Image::new(dst_w, dst_h, PixelType::U8x4);
    let mut resizer = Resizer::new();
    let opts = ResizeOptions::new().resize_alg(ResizeAlg::Convolution(FilterType::CatmullRom));
    resizer
        .resize(&src_img, &mut dst_img, Some(&opts))
        .map_err(|e| format!("resize: {e}"))?;

    // Convert RGBA -> RGB for JPEG encoding.
    let rgba_out = dst_img.buffer();
    let mut rgb = Vec::with_capacity((dst_w * dst_h * 3) as usize);
    for px in rgba_out.as_chunks::<4>().0 {
        rgb.push(px[0]);
        rgb.push(px[1]);
        rgb.push(px[2]);
    }

    let mut encoded = Cursor::new(Vec::new());
    let mut enc = JpegEncoder::new_with_quality(&mut encoded, quality);
    enc.encode(&rgb, dst_w, dst_h, image::ExtendedColorType::Rgb8)
        .map_err(|e| format!("jpeg encode: {e}"))?;

    write_atomic(dest, encoded.get_ref())
}

fn fit_dimensions(w: u32, h: u32, max_side: u32) -> (u32, u32) {
    if w <= max_side && h <= max_side {
        return (w, h);
    }
    if w >= h {
        let new_h = ((u64::from(h) * u64::from(max_side)) / u64::from(w)).max(1) as u32;
        (max_side, new_h)
    } else {
        let new_w = ((u64::from(w) * u64::from(max_side)) / u64::from(h)).max(1) as u32;
        (new_w, max_side)
    }
}

fn write_atomic(dest: &Path, bytes: &[u8]) -> Result<(), String> {
    if dest.exists() {
        return Ok(());
    }
    let tmp = dest.with_extension("tmp");
    fs::write(&tmp, bytes).map_err(|e| format!("write tmp: {e}"))?;
    if let Err(err) = fs::rename(&tmp, dest) {
        let _ = fs::remove_file(&tmp);
        if !dest.exists() {
            return Err(format!("rename artwork: {err}"));
        }
    }
    Ok(())
}

fn mime_to_ext(mime: &str) -> &'static str {
    match mime.to_ascii_lowercase().as_str() {
        "image/png" => "png",
        "image/webp" => "webp",
        "image/gif" => "gif",
        "image/bmp" => "bmp",
        _ => "jpg",
    }
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut s = String::with_capacity(bytes.len() * 2);
    for &b in bytes {
        s.push(HEX[(b >> 4) as usize] as char);
        s.push(HEX[(b & 0x0f) as usize] as char);
    }
    s
}
