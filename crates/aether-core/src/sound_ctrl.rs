use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use aether_db::Db;
use aether_db::repo::{settings, sound as db_sound};
use aether_domain::{
    CompressorParams, CoreError, DelayParams, DspParams, EqBand, EqParams, FilterKind, FxParams,
    FxSource, LimiterMode, LoopRegion, PresetId, PresetRow, ReverbParams, SoundScope, SoundState,
    SpeedMode, StemAvailability, StereoParams, TrackId,
};
use parking_lot::RwLock;

const GLOBAL_FX_SETTING_KEY: &str = "sound.global_fx";
const GLOBAL_SPEED_SETTING_KEY: &str = "sound.global_speed";
const GLOBAL_PITCH_SETTING_KEY: &str = "sound.global_pitch";
const GLOBAL_SPEED_MODE_KEY: &str = "sound.global_speed_mode";
const GLOBAL_GAIN_SETTING_KEY: &str = "sound.global_gain_db";

struct SoundInner {
    current_track: Option<TrackId>,
    current_replaygain_db: f32,
    global_fx: FxParams,
    global_speed: f32,
    global_pitch_cents: i16,
    global_speed_mode: SpeedMode,
    global_gain_db: f32,
    active_preset: Option<PresetId>,
    track_rec: Option<db_sound::TrackSoundRecord>,
}

/// Manages Sound Lab parameters, built-in/custom presets, per-track overrides, and waveform cache.
pub struct SoundController {
    db: Arc<Db>,
    cache_dir: PathBuf,
    inner: RwLock<SoundInner>,
}

impl SoundController {
    pub fn init(db: Arc<Db>, cache_dir: PathBuf) -> Result<Self, CoreError> {
        // Ensure built-in presets exist (idempotent upsert).
        let now_ms = unix_ms();
        let builtins = builtin_presets();
        db.writer()
            .exec(move |tx| {
                for (name, fx) in &builtins {
                    db_sound::save_preset(tx, name, true, fx, now_ms)?;
                }
                Ok(())
            })
            .map_err(|e| CoreError::Db(e.to_string()))?;

        // Load persisted global settings.
        let (global_fx, global_speed, global_pitch_cents, global_speed_mode, global_gain_db) = db
            .readers()
            .read(|conn| {
                let fx = settings::get(conn, GLOBAL_FX_SETTING_KEY)?
                    .and_then(|s| serde_json::from_str::<FxParams>(&s).ok())
                    .unwrap_or_default();
                let speed = settings::get(conn, GLOBAL_SPEED_SETTING_KEY)?
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(1.0)
                    .clamp(0.5, 2.0);
                let pitch = settings::get(conn, GLOBAL_PITCH_SETTING_KEY)?
                    .and_then(|s| s.parse::<i16>().ok())
                    .unwrap_or(0)
                    .clamp(-1200, 1200);
                let mode = settings::get(conn, GLOBAL_SPEED_MODE_KEY)?
                    .and_then(|s| s.parse::<i64>().ok())
                    .and_then(SpeedMode::from_i64)
                    .unwrap_or(SpeedMode::Independent);
                let gain = settings::get(conn, GLOBAL_GAIN_SETTING_KEY)?
                    .and_then(|s| s.parse::<f32>().ok())
                    .unwrap_or(0.0)
                    .clamp(-24.0, 12.0);
                Ok((fx, speed, pitch, mode, gain))
            })
            .map_err(|e| CoreError::Db(e.to_string()))?;

        Ok(Self {
            db,
            cache_dir,
            inner: RwLock::new(SoundInner {
                current_track: None,
                current_replaygain_db: 0.0,
                global_fx,
                global_speed,
                global_pitch_cents,
                global_speed_mode,
                global_gain_db,
                active_preset: None,
                track_rec: None,
            }),
        })
    }

    /// Loads per-track overrides when the active track changes and returns the resulting `SoundState`.
    pub fn on_track_changed(
        &self,
        track: Option<TrackId>,
        replaygain_db: f32,
    ) -> Result<SoundState, CoreError> {
        let rec = match track {
            Some(tid) => self
                .db
                .readers()
                .read(|conn| db_sound::get_track_sound(conn, tid))
                .map_err(|e| CoreError::Db(e.to_string()))?,
            None => None,
        };
        let mut g = self.inner.write();
        g.current_track = track;
        g.current_replaygain_db = replaygain_db;
        g.track_rec = rec;
        Ok(build_state(&g))
    }

    pub fn state(&self) -> SoundState {
        build_state(&self.inner.read())
    }

    pub fn set_speed(&self, speed: f32, scope: SoundScope) -> Result<SoundState, CoreError> {
        let speed = speed.clamp(0.5, 2.0);
        let mut g = self.inner.write();
        match scope {
            SoundScope::Global => {
                g.global_speed = speed;
                let s = speed.to_string();
                let _ = self
                    .db
                    .writer()
                    .exec(move |tx| settings::set(tx, GLOBAL_SPEED_SETTING_KEY, &s));
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    let rec = ensure_track_rec(&mut g, tid);
                    rec.speed = speed;
                    rec.updated_at = unix_ms();
                    let rec_clone = rec.clone();
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
                } else {
                    g.global_speed = speed;
                }
            }
        }
        Ok(build_state(&g))
    }

    pub fn set_pitch(&self, cents: i16, scope: SoundScope) -> Result<SoundState, CoreError> {
        let cents = cents.clamp(-1200, 1200);
        let mut g = self.inner.write();
        match scope {
            SoundScope::Global => {
                g.global_pitch_cents = cents;
                let s = cents.to_string();
                let _ = self
                    .db
                    .writer()
                    .exec(move |tx| settings::set(tx, GLOBAL_PITCH_SETTING_KEY, &s));
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    let rec = ensure_track_rec(&mut g, tid);
                    rec.pitch_cents = cents;
                    rec.updated_at = unix_ms();
                    let rec_clone = rec.clone();
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
                } else {
                    g.global_pitch_cents = cents;
                }
            }
        }
        Ok(build_state(&g))
    }

    pub fn set_speed_mode(
        &self,
        mode: SpeedMode,
        scope: SoundScope,
    ) -> Result<SoundState, CoreError> {
        let mut g = self.inner.write();
        match scope {
            SoundScope::Global => {
                g.global_speed_mode = mode;
                let s = mode.as_i64().to_string();
                let _ = self
                    .db
                    .writer()
                    .exec(move |tx| settings::set(tx, GLOBAL_SPEED_MODE_KEY, &s));
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    let rec = ensure_track_rec(&mut g, tid);
                    rec.speed_mode = mode;
                    rec.updated_at = unix_ms();
                    let rec_clone = rec.clone();
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
                } else {
                    g.global_speed_mode = mode;
                }
            }
        }
        Ok(build_state(&g))
    }

    pub fn set_gain(&self, db_val: f32, scope: SoundScope) -> Result<SoundState, CoreError> {
        let db_val = db_val.clamp(-24.0, 12.0);
        let mut g = self.inner.write();
        match scope {
            SoundScope::Global => {
                g.global_gain_db = db_val;
                let s = db_val.to_string();
                let _ = self
                    .db
                    .writer()
                    .exec(move |tx| settings::set(tx, GLOBAL_GAIN_SETTING_KEY, &s));
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    let rec = ensure_track_rec(&mut g, tid);
                    rec.gain_db = db_val;
                    rec.updated_at = unix_ms();
                    let rec_clone = rec.clone();
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
                } else {
                    g.global_gain_db = db_val;
                }
            }
        }
        Ok(build_state(&g))
    }

    pub fn set_fx(&self, fx: FxParams, scope: SoundScope) -> Result<SoundState, CoreError> {
        let mut g = self.inner.write();
        g.active_preset = None;
        match scope {
            SoundScope::Global => {
                g.global_fx = fx;
                if let Ok(json) = serde_json::to_string(&fx) {
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| settings::set(tx, GLOBAL_FX_SETTING_KEY, &json));
                }
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    let rec = ensure_track_rec(&mut g, tid);
                    rec.fx_override = Some(fx);
                    rec.updated_at = unix_ms();
                    let rec_clone = rec.clone();
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
                } else {
                    g.global_fx = fx;
                }
            }
        }
        Ok(build_state(&g))
    }

    pub fn set_loop(&self, region: Option<LoopRegion>) -> Result<SoundState, CoreError> {
        let valid = region.filter(|r| r.b_ms >= r.a_ms.saturating_add(100));
        let mut g = self.inner.write();
        if let Some(tid) = g.current_track {
            let rec = ensure_track_rec(&mut g, tid);
            rec.loop_region = valid;
            rec.loop_enabled = valid.is_some();
            rec.updated_at = unix_ms();
            let rec_clone = rec.clone();
            let _ = self
                .db
                .writer()
                .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
        }
        Ok(build_state(&g))
    }

    pub fn reset(&self, scope: SoundScope) -> Result<SoundState, CoreError> {
        let mut g = self.inner.write();
        g.active_preset = None;
        match scope {
            SoundScope::Global => {
                g.global_fx = FxParams::default();
                g.global_speed = 1.0;
                g.global_pitch_cents = 0;
                g.global_speed_mode = SpeedMode::Independent;
                g.global_gain_db = 0.0;
                let _ = self.db.writer().exec(|tx| {
                    let _ = settings::delete(tx, GLOBAL_FX_SETTING_KEY);
                    let _ = settings::delete(tx, GLOBAL_SPEED_SETTING_KEY);
                    let _ = settings::delete(tx, GLOBAL_PITCH_SETTING_KEY);
                    let _ = settings::delete(tx, GLOBAL_SPEED_MODE_KEY);
                    let _ = settings::delete(tx, GLOBAL_GAIN_SETTING_KEY);
                    Ok(())
                });
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    g.track_rec = None;
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::delete_track_sound(tx, tid));
                }
            }
        }
        Ok(build_state(&g))
    }

    pub fn list_presets(&self) -> Result<Vec<PresetRow>, CoreError> {
        self.db
            .readers()
            .read(db_sound::list_presets)
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub fn save_preset(&self, name: String, fx: FxParams) -> Result<PresetId, CoreError> {
        let clean = name.trim().to_string();
        if clean.is_empty() {
            return Err(CoreError::InvalidArgument(
                "preset name is empty".to_string(),
            ));
        }
        let now = unix_ms();
        self.db
            .writer()
            .exec(move |tx| db_sound::save_preset(tx, &clean, false, &fx, now))
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub fn delete_preset(&self, id: PresetId) -> Result<(), CoreError> {
        self.db
            .writer()
            .exec(move |tx| {
                db_sound::delete_preset(tx, id)?;
                Ok(())
            })
            .map_err(|e| CoreError::Db(e.to_string()))
    }

    pub fn apply_preset(&self, id: PresetId, scope: SoundScope) -> Result<SoundState, CoreError> {
        let preset = self
            .db
            .readers()
            .read(|conn| db_sound::get_preset(conn, id))
            .map_err(|e| CoreError::Db(e.to_string()))?
            .ok_or(CoreError::NotFound)?;

        let mut g = self.inner.write();
        g.active_preset = Some(id);
        // Apply iconic speed/pitch adjustments for Slowed + Reverb and Nightcore presets cleanly.
        let (preset_speed, preset_mode) = match preset.name.as_str() {
            "Slowed + Reverb" => (Some(0.85f32), Some(SpeedMode::Varispeed)),
            "Nightcore" => (Some(1.22f32), Some(SpeedMode::Varispeed)),
            "Flat" => (Some(1.0f32), Some(SpeedMode::Independent)),
            _ => (None, None),
        };

        match scope {
            SoundScope::Global => {
                g.global_fx = preset.params;
                if let Some(sp) = preset_speed {
                    g.global_speed = sp;
                }
                if let Some(m) = preset_mode {
                    g.global_speed_mode = m;
                }
                let json = serde_json::to_string(&preset.params).unwrap_or_default();
                let sp_s = g.global_speed.to_string();
                let mode_s = g.global_speed_mode.as_i64().to_string();
                let _ = self.db.writer().exec(move |tx| {
                    settings::set(tx, GLOBAL_FX_SETTING_KEY, &json)?;
                    settings::set(tx, GLOBAL_SPEED_SETTING_KEY, &sp_s)?;
                    settings::set(tx, GLOBAL_SPEED_MODE_KEY, &mode_s)?;
                    Ok(())
                });
            }
            SoundScope::CurrentTrack => {
                if let Some(tid) = g.current_track {
                    let rec = ensure_track_rec(&mut g, tid);
                    rec.fx_override = Some(preset.params);
                    if let Some(sp) = preset_speed {
                        rec.speed = sp;
                    }
                    if let Some(m) = preset_mode {
                        rec.speed_mode = m;
                    }
                    rec.updated_at = unix_ms();
                    let rec_clone = rec.clone();
                    let _ = self
                        .db
                        .writer()
                        .exec(move |tx| db_sound::upsert_track_sound(tx, &rec_clone));
                } else {
                    g.global_fx = preset.params;
                }
            }
        }
        Ok(build_state(&g))
    }

    /// Computes or reads cached min/max peak waveform (`buckets` entries, values in `-127..=127`).
    pub fn waveform_for_file(
        &self,
        audio_path: &Path,
        buckets: u16,
    ) -> Result<Vec<(i8, i8)>, CoreError> {
        let req_buckets = usize::from(buckets.clamp(16, 2048));
        let wf_dir = self.cache_dir.join("waveforms");
        let _ = fs::create_dir_all(&wf_dir);

        let meta = fs::metadata(audio_path).map_err(|e| CoreError::Io(e.to_string()))?;
        let key_hash =
            blake3::hash(format!("{}|{}", audio_path.to_string_lossy(), meta.len()).as_bytes());
        let cache_file = wf_dir.join(format!("{}.bin", key_hash.to_hex()));

        // Base cache resolution: 1024 buckets (2 KB per track on disk).
        const BASE_BUCKETS: usize = 1024;
        let base_peaks: Vec<(i8, i8)> = if let Ok(raw) = fs::read(&cache_file)
            && raw.len() == BASE_BUCKETS * 2
        {
            raw.as_chunks::<2>()
                .0
                .iter()
                .map(|c| (c[0] as i8, c[1] as i8))
                .collect()
        } else {
            let (_, samples) = aether_audio::decode_file_raw(audio_path)
                .map_err(|e| CoreError::Audio(e.to_string()))?;
            let peaks = compute_peaks(&samples, BASE_BUCKETS);
            let mut bytes = Vec::with_capacity(peaks.len() * 2);
            for &(mn, mx) in &peaks {
                bytes.push(mn as u8);
                bytes.push(mx as u8);
            }
            let _ = fs::write(&cache_file, &bytes);
            peaks
        };

        Ok(downsample_peaks(&base_peaks, req_buckets))
    }
}

fn ensure_track_rec(g: &mut SoundInner, track_id: TrackId) -> &mut db_sound::TrackSoundRecord {
    g.track_rec
        .get_or_insert_with(|| db_sound::TrackSoundRecord {
            track_id,
            speed: g.global_speed,
            pitch_cents: g.global_pitch_cents,
            speed_mode: g.global_speed_mode,
            gain_db: g.global_gain_db,
            loop_region: None,
            loop_enabled: false,
            fx_override: None,
            stem_mix: None,
            updated_at: unix_ms(),
        })
}

fn build_state(g: &SoundInner) -> SoundState {
    let (speed, pitch_cents, speed_mode, gain_db, fx, fx_source, loop_region) =
        if let Some(ref rec) = g.track_rec {
            let (fx, src) = if let Some(ov) = rec.fx_override {
                let s = g
                    .active_preset
                    .map(FxSource::Preset)
                    .unwrap_or(FxSource::Track);
                (ov, s)
            } else {
                let s = g
                    .active_preset
                    .map(FxSource::Preset)
                    .unwrap_or(FxSource::Global);
                (g.global_fx, s)
            };
            (
                rec.speed,
                rec.pitch_cents,
                rec.speed_mode,
                rec.gain_db,
                fx,
                src,
                if rec.loop_enabled {
                    rec.loop_region
                } else {
                    None
                },
            )
        } else {
            let src = g
                .active_preset
                .map(FxSource::Preset)
                .unwrap_or(FxSource::Global);
            (
                g.global_speed,
                g.global_pitch_cents,
                g.global_speed_mode,
                g.global_gain_db,
                g.global_fx,
                src,
                None,
            )
        };

    SoundState {
        track: g.current_track,
        effective: DspParams {
            speed,
            pitch_cents,
            speed_mode,
            gain_db,
            replaygain_db: g.current_replaygain_db,
            fx,
            stems: None,
        },
        fx_source,
        loop_region,
        stems_available: StemAvailability::Unsupported,
    }
}

fn compute_peaks(interleaved_stereo: &[f32], buckets: usize) -> Vec<(i8, i8)> {
    let frames = interleaved_stereo.len() / 2;
    if frames == 0 || buckets == 0 {
        return vec![(0, 0); buckets];
    }
    let mut out = Vec::with_capacity(buckets);
    for b in 0..buckets {
        let start = (b * frames) / buckets;
        let end = (((b + 1) * frames) / buckets).max(start + 1).min(frames);
        let mut mn = 0.0f32;
        let mut mx = 0.0f32;
        for f in start..end {
            let mono = 0.5 * (interleaved_stereo[f * 2] + interleaved_stereo[f * 2 + 1]);
            if mono < mn {
                mn = mono;
            }
            if mono > mx {
                mx = mono;
            }
        }
        let qmin = (mn.clamp(-1.0, 1.0) * 127.0).round() as i8;
        let qmax = (mx.clamp(-1.0, 1.0) * 127.0).round() as i8;
        out.push((qmin, qmax));
    }
    out
}

fn downsample_peaks(base: &[(i8, i8)], target: usize) -> Vec<(i8, i8)> {
    if base.is_empty() || target == 0 {
        return Vec::new();
    }
    if base.len() == target {
        return base.to_vec();
    }
    let mut out = Vec::with_capacity(target);
    for i in 0..target {
        let s = (i * base.len()) / target;
        let e = (((i + 1) * base.len()) / target).max(s + 1).min(base.len());
        let mut mn = 0i8;
        let mut mx = 0i8;
        for &(a, b) in &base[s..e] {
            if a < mn {
                mn = a;
            }
            if b > mx {
                mx = b;
            }
        }
        out.push((mn, mx));
    }
    out
}

pub fn default_eq_bands() -> [EqBand; 10] {
    let freqs = [
        31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
    ];
    std::array::from_fn(|i| EqBand {
        enabled: true,
        kind: match i {
            0 => FilterKind::LowShelf,
            9 => FilterKind::HighShelf,
            _ => FilterKind::Peaking,
        },
        freq_hz: freqs[i],
        gain_db: 0.0,
        q: 1.414,
    })
}

fn eq_from_gains(preamp_db: f32, gains: [f32; 10]) -> EqParams {
    let mut bands = default_eq_bands();
    for (b, g) in bands.iter_mut().zip(gains) {
        b.gain_db = g;
    }
    EqParams { preamp_db, bands }
}

fn builtin_presets() -> Vec<(&'static str, FxParams)> {
    vec![
        ("Flat", FxParams::default()),
        (
            "Bass Boost",
            FxParams {
                version: 1,
                eq: Some(eq_from_gains(
                    -2.0,
                    [6.5, 5.5, 3.5, 1.5, 0.0, 0.0, 0.0, 0.5, 1.0, 1.0],
                )),
                compressor: None,
                delay: None,
                reverb: None,
                stereo: StereoParams::default(),
                limiter: LimiterMode::Auto,
            },
        ),
        (
            "Vocal",
            FxParams {
                version: 1,
                eq: Some(eq_from_gains(
                    -1.0,
                    [-2.0, -1.5, -1.0, 0.5, 2.0, 3.5, 3.5, 2.5, 1.0, 0.0],
                )),
                compressor: Some(CompressorParams {
                    threshold_db: -18.0,
                    ratio: 2.5,
                    attack_ms: 8.0,
                    release_ms: 120.0,
                    makeup_db: 1.5,
                    mix: 0.65,
                }),
                delay: None,
                reverb: None,
                stereo: StereoParams::default(),
                limiter: LimiterMode::Auto,
            },
        ),
        (
            "Slowed + Reverb",
            FxParams {
                version: 1,
                eq: Some(eq_from_gains(
                    -1.5,
                    [3.0, 2.5, 1.0, 0.0, -0.5, -1.0, -1.5, -2.0, -2.5, -3.0],
                )),
                compressor: None,
                delay: Some(DelayParams {
                    time_ms: 340.0,
                    feedback: 0.25,
                    damping_hz: 4500.0,
                    mix: 0.14,
                }),
                reverb: Some(ReverbParams {
                    room_size: 0.82,
                    decay: 0.72,
                    predelay_ms: 30.0,
                    damping: 0.45,
                    width: 1.0,
                    mix: 0.34,
                }),
                stereo: StereoParams {
                    balance: 0.0,
                    width: 1.25,
                    mono: false,
                    swap_lr: false,
                },
                limiter: LimiterMode::Auto,
            },
        ),
        (
            "Nightcore",
            FxParams {
                version: 1,
                eq: Some(eq_from_gains(
                    -1.0,
                    [2.5, 2.0, 0.5, 0.0, 0.5, 1.0, 1.5, 2.5, 3.0, 2.5],
                )),
                compressor: None,
                delay: None,
                reverb: None,
                stereo: StereoParams {
                    balance: 0.0,
                    width: 1.12,
                    mono: false,
                    swap_lr: false,
                },
                limiter: LimiterMode::Auto,
            },
        ),
        (
            "Lo-Fi",
            FxParams {
                version: 1,
                eq: Some(eq_from_gains(
                    0.0,
                    [-4.0, -1.5, 1.5, 2.5, 1.5, 0.0, -2.5, -5.5, -8.5, -11.0],
                )),
                compressor: Some(CompressorParams {
                    threshold_db: -16.0,
                    ratio: 4.0,
                    attack_ms: 15.0,
                    release_ms: 180.0,
                    makeup_db: 2.0,
                    mix: 0.75,
                }),
                delay: None,
                reverb: Some(ReverbParams {
                    room_size: 0.55,
                    decay: 0.45,
                    predelay_ms: 18.0,
                    damping: 0.7,
                    width: 0.85,
                    mix: 0.18,
                }),
                stereo: StereoParams {
                    balance: 0.0,
                    width: 0.85,
                    mono: false,
                    swap_lr: false,
                },
                limiter: LimiterMode::Auto,
            },
        ),
        (
            "Mono Check",
            FxParams {
                version: 1,
                eq: None,
                compressor: None,
                delay: None,
                reverb: None,
                stereo: StereoParams {
                    balance: 0.0,
                    width: 0.0,
                    mono: true,
                    swap_lr: false,
                },
                limiter: LimiterMode::Auto,
            },
        ),
    ]
}

fn unix_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}
