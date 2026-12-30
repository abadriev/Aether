use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::AtomicBool;
use std::time::{Duration, Instant};

use aether_audio::{
    AudioEngine, CpalOutput, DefaultSourceOpener, EngineCommand, EngineConfig, EngineEvent,
    SourceSpec, list_output_devices, render_file_with_fx,
};
use aether_db::Db;
use aether_db::repo::artworks;
use aether_db::repo::media_files::{self, NewMediaFile};
use aether_db::repo::roots;
use aether_db::repo::tracks::{self, NewTrack};
use aether_domain::{
    Availability, CompressorParams, DelayParams, DspParams, EqBand, EqParams, FilterKind, FxParams,
    LimiterMode, MediaFileKind, Origin, ReverbParams, RootLocation, ScanMode, ScanTicket,
    SessionId, SpeedMode, StereoParams, TrackQuery, TrackScope, TrackSort,
};
use aether_library::{ScanConfig, Scanner};
use clap::{Parser, Subcommand, ValueEnum};
use crossbeam_channel::bounded;

#[derive(Parser)]
#[command(
    name = "aether-cli",
    about = "Headless test and benchmark harness for Aether core"
)]
struct Cli {
    #[command(subcommand)]
    cmd: Command,
}

#[derive(Clone, Copy, ValueEnum)]
enum CliScanMode {
    Incremental,
    Full,
}

impl From<CliScanMode> for ScanMode {
    fn from(m: CliScanMode) -> Self {
        match m {
            CliScanMode::Incremental => ScanMode::Incremental,
            CliScanMode::Full => ScanMode::Full,
        }
    }
}

#[derive(Subcommand)]
enum Command {
    /// Generate N synthetic tracks and benchmark bulk insert, FTS5 prefix search, and window fetch.
    BenchDb {
        #[arg(long, default_value_t = 50_000)]
        count: usize,
        #[arg(long, default_value_t = 100)]
        queries: usize,
        #[arg(long)]
        path: Option<PathBuf>,
    },
    /// Scan a local music directory into an Aether SQLite database with live progress.
    Scan {
        /// Directory containing local audio files.
        dir: PathBuf,
        #[arg(long)]
        db: Option<PathBuf>,
        #[arg(long)]
        cache: Option<PathBuf>,
        #[arg(long, value_enum, default_value_t = CliScanMode::Incremental)]
        mode: CliScanMode,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Generate N real tiny audio files (+ corrupt files) and benchmark initial scan, re-scan, and cancel.
    BenchScan {
        #[arg(long, default_value_t = 10_000)]
        count: usize,
        #[arg(long)]
        threads: Option<usize>,
    },
    /// Play one or more audio files gaplessly on the default output device (stdin: p=pause/resume, s <sec>=seek, n=next, q=quit).
    Play {
        #[arg(required = true)]
        files: Vec<PathBuf>,
        #[arg(long, default_value_t = 1.0)]
        volume: f32,
    },
    /// Offline Sound Lab DSP render & CPU load benchmark on an audio file.
    Fx {
        file: PathBuf,
        #[arg(long, default_value_t = 1.0)]
        speed: f32,
        #[arg(long, default_value_t = 0, allow_hyphen_values = true)]
        pitch: i16,
        #[arg(long, default_value_t = false)]
        varispeed: bool,
        #[arg(long, default_value_t = 0.0, allow_hyphen_values = true)]
        gain: f32,
        #[arg(long, default_value_t = false)]
        full_chain: bool,
        #[arg(long)]
        target_rate: Option<u32>,
    },
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    tracing_subscriber::fmt()
        .with_env_filter(tracing_subscriber::EnvFilter::from_default_env())
        .init();

    let cli = Cli::parse();
    match cli.cmd {
        Command::BenchDb {
            count,
            queries,
            path,
        } => run_bench_db(count, queries, path),
        Command::Scan {
            dir,
            db,
            cache,
            mode,
            threads,
        } => run_scan(dir, db, cache, mode.into(), threads),
        Command::BenchScan { count, threads } => run_bench_scan(count, threads),
        Command::Play { files, volume } => run_play(files, volume),
        Command::Fx {
            file,
            speed,
            pitch,
            varispeed,
            gain,
            full_chain,
            target_rate,
        } => run_fx(file, speed, pitch, varispeed, gain, full_chain, target_rate),
    }
}

fn run_play(files: Vec<PathBuf>, volume: f32) -> Result<(), Box<dyn std::error::Error>> {
    let devices = list_output_devices();
    if let Some(def) = devices.iter().find(|d| d.is_default) {
        println!(
            "Output device: {} (total {} devices)",
            def.name,
            devices.len()
        );
    }

    let (ev_tx, ev_rx) = bounded(128);
    let lost = Arc::new(AtomicBool::new(false));
    let output = CpalOutput::new(None, Arc::clone(&lost));
    let engine = AudioEngine::spawn_with_device_lost(
        EngineConfig::default(),
        Arc::new(DefaultSourceOpener),
        Box::new(output),
        lost,
        ev_tx,
    )?;

    engine.send(EngineCommand::SetVolume(volume.clamp(0.0, 1.0)));
    let mut idx = 0usize;
    let load_track = |eng: &AudioEngine, i: usize, list: &[PathBuf]| {
        eng.send(EngineCommand::Load {
            session: SessionId((i + 1) as u64),
            source: SourceSpec::File(list[i].clone()),
            start_ms: 0,
            autoplay: true,
            gain_db: 0.0,
        });
        if i + 1 < list.len() {
            eng.send(EngineCommand::Preload {
                session: SessionId((i + 2) as u64),
                source: SourceSpec::File(list[i + 1].clone()),
                gain_db: 0.0,
            });
        }
    };
    load_track(&engine, idx, &files);
    println!(
        "Playing {} — commands: [p]ause/resume, [s <sec>] seek, [n]ext, [q]uit",
        files[idx].display()
    );

    let (cmd_tx, cmd_rx) = bounded::<String>(16);
    std::thread::spawn(move || {
        let stdin = std::io::stdin();
        for line in stdin.lock().lines().map_while(Result::ok) {
            if cmd_tx.send(line).is_err() {
                break;
            }
        }
    });

    let mut paused = false;
    loop {
        while let Ok(line) = cmd_rx.try_recv() {
            let trimmed = line.trim();
            if trimmed == "q" {
                engine.shutdown();
                return Ok(());
            } else if trimmed == "p" {
                paused = !paused;
                engine.send(if paused {
                    EngineCommand::Pause
                } else {
                    EngineCommand::Play
                });
                println!("{}", if paused { "Paused" } else { "Playing" });
            } else if trimmed == "n" {
                if idx + 1 < files.len() {
                    idx += 1;
                    load_track(&engine, idx, &files);
                    println!("Next -> {}", files[idx].display());
                }
            } else if let Some(rest) = trimmed.strip_prefix("s ")
                && let Ok(secs) = rest.trim().parse::<u64>()
            {
                engine.send(EngineCommand::Seek { ms: secs * 1000 });
            }
        }

        match ev_rx.recv_timeout(Duration::from_millis(100)) {
            Ok(EngineEvent::Started {
                session,
                duration_ms,
                format,
            }) => {
                println!(
                    "Started session {} ({} Hz, {} ch, dur {:?} ms)",
                    session.0, format.sample_rate, format.channels, duration_ms
                );
            }
            Ok(EngineEvent::Transitioned { from, to }) => {
                idx = (to.0 as usize).saturating_sub(1);
                println!("Gapless transition {} -> {}", from.0, to.0);
                if idx + 1 < files.len() {
                    engine.send(EngineCommand::Preload {
                        session: SessionId((idx + 2) as u64),
                        source: SourceSpec::File(files[idx + 1].clone()),
                        gain_db: 0.0,
                    });
                }
            }
            Ok(EngineEvent::Ended { session }) => {
                println!("Ended session {}", session.0);
                break;
            }
            Ok(EngineEvent::Error { error, .. }) => {
                eprintln!("Audio error: {error}");
                break;
            }
            _ => {}
        }
    }

    engine.shutdown();
    Ok(())
}

fn run_fx(
    file: PathBuf,
    speed: f32,
    pitch: i16,
    varispeed: bool,
    gain: f32,
    full_chain: bool,
    target_rate: Option<u32>,
) -> Result<(), Box<dyn std::error::Error>> {
    let fx = if full_chain {
        let freqs = [
            31.0, 62.0, 125.0, 250.0, 500.0, 1000.0, 2000.0, 4000.0, 8000.0, 16000.0,
        ];
        let mut bands: [EqBand; 10] = std::array::from_fn(|i| EqBand {
            enabled: true,
            kind: FilterKind::Peaking,
            freq_hz: freqs[i],
            gain_db: if i == 1 {
                3.5
            } else if i == 5 {
                -1.5
            } else {
                0.0
            },
            q: 1.414,
        });
        bands[0].kind = FilterKind::LowShelf;
        bands[9].kind = FilterKind::HighShelf;
        FxParams {
            version: 1,
            eq: Some(EqParams {
                preamp_db: 0.0,
                bands,
            }),
            compressor: Some(CompressorParams {
                threshold_db: -14.0,
                ratio: 3.0,
                attack_ms: 10.0,
                release_ms: 120.0,
                makeup_db: 1.0,
                mix: 0.8,
            }),
            delay: Some(DelayParams {
                time_ms: 280.0,
                feedback: 0.35,
                damping_hz: 6000.0,
                mix: 0.2,
            }),
            reverb: Some(ReverbParams {
                room_size: 0.7,
                decay: 0.6,
                predelay_ms: 25.0,
                damping: 0.4,
                width: 0.9,
                mix: 0.25,
            }),
            stereo: StereoParams {
                balance: 0.0,
                width: 1.15,
                mono: false,
                swap_lr: false,
            },
            limiter: LimiterMode::Auto,
        }
    } else {
        FxParams::default()
    };

    let params = DspParams {
        speed,
        pitch_cents: pitch,
        speed_mode: if varispeed {
            SpeedMode::Varispeed
        } else {
            SpeedMode::Independent
        },
        gain_db: gain,
        replaygain_db: 0.0,
        fx,
        stems: None,
    };

    let t0 = Instant::now();
    let (fmt, samples) = render_file_with_fx(&file, params, target_rate)?;
    let elapsed_s = t0.elapsed().as_secs_f64();
    let audio_s = (samples.len() / 2) as f64 / f64::from(fmt.sample_rate);
    let cpu_pct = if audio_s > 0.0 {
        (elapsed_s / audio_s) * 100.0
    } else {
        0.0
    };
    let peak = samples.iter().map(|s| s.abs()).fold(0.0f32, f32::max);
    println!(
        "Rendered {:.2} s ({} Hz, {} ch, {} frames) in {:.2} ms | CPU load: {:.2}% real-time | peak: {:.4}",
        audio_s,
        fmt.sample_rate,
        fmt.channels,
        samples.len() / 2,
        elapsed_s * 1000.0,
        cpu_pct,
        peak
    );
    Ok(())
}

fn run_scan(
    dir: PathBuf,
    db_opt: Option<PathBuf>,
    cache_opt: Option<PathBuf>,
    mode: ScanMode,
    threads: Option<usize>,
) -> Result<(), Box<dyn std::error::Error>> {
    let _tmp = if db_opt.is_none() || cache_opt.is_none() {
        Some(tempfile::tempdir()?)
    } else {
        None
    };
    let db_path = match db_opt {
        Some(p) => p,
        None => _tmp
            .as_ref()
            .ok_or("missing tempdir")?
            .path()
            .join("aether.db"),
    };
    let cache_dir = match cache_opt {
        Some(p) => p,
        None => _tmp.as_ref().ok_or("missing tempdir")?.path().join("cache"),
    };

    let db = Db::open(&db_path)?;
    let canon_dir = std::fs::canonicalize(&dir).unwrap_or(dir);
    let root_path_str = canon_dir.to_string_lossy().to_string();
    let root_id = db.writer().exec(move |tx| {
        roots::add(
            tx,
            &RootLocation {
                path: root_path_str,
                bookmark: None,
            },
        )
    })?;

    let cfg = ScanConfig {
        cache_dir,
        mode,
        threads,
        ticket: ScanTicket(1),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let summary = Scanner::scan_root(&db, root_id, canon_dir, &cfg, cancel, |p| {
        println!(
            "[scan] {}/{} | added={} updated={} failed={} done={}",
            p.scanned,
            p.total.map(|t| t.to_string()).unwrap_or_else(|| "?".into()),
            p.added,
            p.updated,
            p.failed,
            p.done
        );
    })?;

    let art_count = db.readers().read(artworks::count)?;
    let track_count = db.readers().read(tracks::count_library)?;
    println!(
        "Scan complete in {} ms: walked={} unchanged={} added={} updated={} moved={} removed={} failed={} | tracks={} artworks={}",
        summary.elapsed_ms,
        summary.walked,
        summary.unchanged,
        summary.added,
        summary.updated,
        summary.moved,
        summary.removed,
        summary.failed,
        track_count,
        art_count
    );

    db.shutdown()?;
    Ok(())
}

fn run_bench_scan(count: usize, threads: Option<usize>) -> Result<(), Box<dyn std::error::Error>> {
    let tmp = tempfile::tempdir()?;
    let music_dir = tmp.path().join("music");
    let cache_dir = tmp.path().join("cache");
    let db_path = tmp.path().join("scan_bench.db");
    std::fs::create_dir_all(&music_dir)?;

    let gen_start = Instant::now();
    // Spread across 100 album folders (100 tracks per folder) to resemble a real music library.
    let wav_template = minimal_wav_bytes();
    let corrupt_count = 10usize.min(count / 100);
    for i in 0..count {
        let folder = music_dir.join(format!("Album_{:03}", i / 100));
        if i % 100 == 0 {
            std::fs::create_dir_all(&folder)?;
        }
        if i < corrupt_count {
            std::fs::write(
                folder.join(format!("corrupt_{i:05}.mp3")),
                b"NOT_AN_AUDIO_FILE",
            )?;
        } else {
            let p = folder.join(format!("Track_{i:05}.wav"));
            write_unique_wav(&p, &wav_template, i as u32)?;
        }
    }
    println!(
        "Generated {} files ({} corrupt) in {:.2} s",
        count,
        corrupt_count,
        gen_start.elapsed().as_secs_f64()
    );

    let db = Db::open(&db_path)?;
    let root_path_str = music_dir.to_string_lossy().to_string();
    let root_id = db.writer().exec(move |tx| {
        roots::add(
            tx,
            &RootLocation {
                path: root_path_str,
                bookmark: None,
            },
        )
    })?;

    let cfg = ScanConfig {
        cache_dir: cache_dir.clone(),
        mode: ScanMode::Incremental,
        threads,
        ticket: ScanTicket(1),
    };

    // 1. Initial scan
    let cancel1 = Arc::new(AtomicBool::new(false));
    let s1 = Scanner::scan_root(&db, root_id, music_dir.clone(), &cfg, cancel1, |_| {})?;
    println!(
        "Initial scan ({} files): {} ms | added={} failed={}",
        s1.walked, s1.elapsed_ms, s1.added, s1.failed
    );

    // 2. Unchanged incremental re-scan (DoD: <= 1500 ms)
    let cancel2 = Arc::new(AtomicBool::new(false));
    let s2 = Scanner::scan_root(&db, root_id, music_dir.clone(), &cfg, cancel2, |_| {})?;
    println!(
        "Unchanged re-scan ({} files): {} ms | unchanged={} added={} updated={} failed={}",
        s2.walked, s2.elapsed_ms, s2.unchanged, s2.added, s2.updated, s2.failed
    );

    // 3. Cancellation latency test on full re-scan (DoD: <= 200 ms)
    let cancel3 = Arc::new(AtomicBool::new(false));
    let cancel_trigger = Arc::clone(&cancel3);
    let cancel_started = Arc::new(parking_lot::Mutex::new(None::<Instant>));
    let cancel_started_clone = Arc::clone(&cancel_started);
    let trigger_handle = std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(30));
        *cancel_started_clone.lock() = Some(Instant::now());
        cancel_trigger.store(true, std::sync::atomic::Ordering::Relaxed);
    });
    let full_cfg = ScanConfig {
        mode: ScanMode::Full,
        ticket: ScanTicket(3),
        ..cfg
    };
    let s3 = Scanner::scan_root(&db, root_id, music_dir, &full_cfg, cancel3, |_| {})?;
    let _ = trigger_handle.join();
    let cancel_ms = cancel_started
        .lock()
        .map(|t| t.elapsed().as_secs_f64() * 1000.0)
        .unwrap_or(0.0);
    println!(
        "Cancel latency (Full scan): {:.2} ms | cancelled={}",
        cancel_ms, s3.cancelled
    );

    db.shutdown()?;
    Ok(())
}

/// Builds a valid 44.1 kHz 16-bit stereo PCM WAV header + 0.1 s silent payload (~17 KB? No, 256 frames = 1068 bytes).
fn minimal_wav_bytes() -> Vec<u8> {
    let sample_rate: u32 = 44_100;
    let channels: u16 = 2;
    let bits_per_sample: u16 = 16;
    let frames: u32 = 64;
    let data_len = frames * u32::from(channels) * u32::from(bits_per_sample / 8);
    let byte_rate = sample_rate * u32::from(channels) * u32::from(bits_per_sample / 8);
    let block_align = channels * (bits_per_sample / 8);
    let riff_size = 36 + data_len;

    let mut buf = Vec::with_capacity(44 + data_len as usize);
    buf.extend_from_slice(b"RIFF");
    buf.extend_from_slice(&riff_size.to_le_bytes());
    buf.extend_from_slice(b"WAVE");
    buf.extend_from_slice(b"fmt ");
    buf.extend_from_slice(&16u32.to_le_bytes());
    buf.extend_from_slice(&1u16.to_le_bytes()); // PCM
    buf.extend_from_slice(&channels.to_le_bytes());
    buf.extend_from_slice(&sample_rate.to_le_bytes());
    buf.extend_from_slice(&byte_rate.to_le_bytes());
    buf.extend_from_slice(&block_align.to_le_bytes());
    buf.extend_from_slice(&bits_per_sample.to_le_bytes());
    buf.extend_from_slice(b"data");
    buf.extend_from_slice(&data_len.to_le_bytes());
    buf.resize(44 + data_len as usize, 0);
    buf
}

fn write_unique_wav(path: &Path, template: &[u8], seed: u32) -> std::io::Result<()> {
    let mut bytes = template.to_vec();
    // Stamp unique sample bytes so every file has a distinct partial hash.
    let s = seed.to_le_bytes();
    bytes[44..48].copy_from_slice(&s);
    std::fs::write(path, bytes)
}

fn run_bench_db(
    count: usize,
    queries: usize,
    path: Option<PathBuf>,
) -> Result<(), Box<dyn std::error::Error>> {
    let _tmp = if path.is_none() {
        Some(tempfile::tempdir()?)
    } else {
        None
    };
    let db_path = match path {
        Some(p) => p,
        None => _tmp
            .as_ref()
            .ok_or("missing tempdir")?
            .path()
            .join("bench_50k.db"),
    };
    if db_path.exists() {
        std::fs::remove_file(&db_path)?;
    }

    let open_start = Instant::now();
    let db = Db::open(&db_path)?;
    let open_ms = open_start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "SQLite version: {} | open+migrate: {:.2} ms",
        db.sqlite_version(),
        open_ms
    );

    let root_id = db.writer().exec(|tx| {
        roots::add(
            tx,
            &RootLocation {
                path: "C:/Music/Synthetic".to_string(),
                bookmark: None,
            },
        )
    })?;

    let artists = [
        "Linkin Park",
        "Daft Punk",
        "Radiohead",
        "Кино",
        "Ёлка",
        "Aphex Twin",
        "Boards of Canada",
        "Burial",
        "Massive Attack",
        "Portishead",
        "M83",
        "Nujabes",
        "Björk",
        "Deftones",
        "Four Tet",
        "Bicep",
    ];
    let albums = [
        "Meteora",
        "Discovery",
        "OK Computer",
        "Группа крови",
        "Точки расставлены",
        "Selected Ambient Works",
        "Geogaddi",
        "Untrue",
        "Mezzanine",
        "Dummy",
        "Hurry Up, We're Dreaming",
        "Modal Soul",
        "Homogenic",
        "White Pony",
        "There Is Love in You",
        "Isles",
    ];
    let titles = [
        "Midnight",
        "Shadow",
        "Electric",
        "Echo",
        "Dream",
        "Pulse",
        "Velvet",
        "Horizon",
        "Звезда",
        "Север",
        "Прованс",
        "Свет",
        "Drift",
        "Signal",
        "Glass",
        "Nocturne",
    ];

    let insert_start = Instant::now();
    let batch_size = 5000usize;
    let mut inserted = 0usize;
    while inserted < count {
        let take = batch_size.min(count - inserted);
        let start_idx = inserted;
        let mut batch = Vec::with_capacity(take);
        for offset in 0..take {
            let idx = start_idx + offset;
            let a = artists[idx % artists.len()];
            let al = albums[(idx / 5) % albums.len()];
            let w1 = titles[idx % titles.len()];
            let w2 = titles[(idx / 11) % titles.len()];
            batch.push(NewTrack {
                title: format!("{w1} {w2} #{idx}"),
                artist_display: a.to_string(),
                album_id: None,
                album_title_for_fts: Some(al.to_string()),
                track_no: Some((idx % 16) as u32 + 1),
                disc_no: Some(1),
                year: Some(1990 + (idx % 36) as i32),
                genre: None,
                duration_ms: 170_000 + (idx % 180) as u32 * 1000,
                isrc: None,
                origin: Origin::Local,
                availability: Availability::Offline,
                in_library: true,
                artwork_id: None,
                replaygain_track_db: None,
                replaygain_album_db: None,
                now_ms: 1_700_000_000_000 + idx as i64,
            });
        }

        db.writer().exec(move |tx| {
            let ids = tracks::insert_batch(tx, &batch)?;
            for (offset, tid) in ids.into_iter().enumerate() {
                let idx = start_idx + offset;
                let is_flac = idx % 2 == 0;
                media_files::insert(
                    tx,
                    &NewMediaFile {
                        track_id: tid,
                        kind: MediaFileKind::Local,
                        root_id: Some(root_id),
                        path: if is_flac {
                            format!("track_{idx}.flac")
                        } else {
                            format!("track_{idx}.mp3")
                        },
                        size_bytes: if is_flac { 35_000_000 } else { 8_000_000 },
                        mtime_ns: 1_700_000_000_000_000_000,
                        partial_hash: None,
                        file_ext: if is_flac { "flac" } else { "mp3" }.to_string(),
                        codec: if is_flac { "flac" } else { "mp3" }.to_string(),
                        container: Some(if is_flac { "flac" } else { "mp3" }.to_string()),
                        sample_rate: Some(if is_flac { 96_000 } else { 44_100 }),
                        channels: Some(2),
                        bit_depth: if is_flac { Some(24) } else { None },
                        bitrate_kbps: if is_flac { None } else { Some(320) },
                        scanned_at: 1_700_000_000_000,
                    },
                )?;
            }
            Ok(())
        })?;
        inserted += take;
    }
    let insert_elapsed = insert_start.elapsed();
    println!(
        "Inserted {} tracks (+ media_files + FTS5) in {:.3} s ({:.0} tracks/s)",
        count,
        insert_elapsed.as_secs_f64(),
        count as f64 / insert_elapsed.as_secs_f64()
    );

    let sample_queries = [
        "lin mid",
        "daf dis",
        "елк пров",
        "кин звез",
        "bjo hom",
        "rad ok",
        "aphex sel",
        "bur unt",
        "mas mez",
        "m83 hur",
    ];

    let mut search_latencies: Vec<Duration> = Vec::with_capacity(queries);
    let mut total_hits = 0usize;
    for i in 0..queries {
        let q = sample_queries[i % sample_queries.len()];
        let t0 = Instant::now();
        let hits = db
            .readers()
            .read_interruptible_search(|conn| tracks::search_track_ids_fts(conn, q, 50))?;
        search_latencies.push(t0.elapsed());
        total_hits += hits.len();
    }
    search_latencies.sort();
    let p50 = percentile(&search_latencies, 50);
    let p95 = percentile(&search_latencies, 95);
    let p99 = percentile(&search_latencies, 99);
    println!(
        "FTS5 prefix search ({} runs, total hits {}): p50={:.2} ms | p95={:.2} ms | p99={:.2} ms",
        queries,
        total_hits,
        p50.as_secs_f64() * 1000.0,
        p95.as_secs_f64() * 1000.0,
        p99.as_secs_f64() * 1000.0
    );

    let list_start = Instant::now();
    let all_ids = db.readers().read(|conn| {
        tracks::open_list_ids(
            conn,
            &TrackQuery {
                scope: TrackScope::Library,
                sort: TrackSort::AddedDesc,
                filter: None,
            },
        )
    })?;
    let list_ms = list_start.elapsed().as_secs_f64() * 1000.0;

    let win_start = Instant::now();
    let window_slice = &all_ids[..all_ids.len().min(100)];
    let rows = db
        .readers()
        .read(|conn| tracks::fetch_rows_by_ids(conn, window_slice))?;
    let win_ms = win_start.elapsed().as_secs_f64() * 1000.0;
    println!(
        "open_list({} IDs): {:.2} ms | fetch_rows(100): {:.2} ms (got {} rows)",
        all_ids.len(),
        list_ms,
        win_ms,
        rows.len()
    );

    let db_bytes = std::fs::metadata(&db_path)?.len();
    println!(
        "DB file size: {:.2} MB",
        db_bytes as f64 / (1024.0 * 1024.0)
    );

    db.shutdown()?;
    Ok(())
}

fn percentile(sorted: &[Duration], pct: usize) -> Duration {
    if sorted.is_empty() {
        return Duration::ZERO;
    }
    let idx = ((sorted.len() * pct) / 100).min(sorted.len() - 1);
    sorted[idx]
}
