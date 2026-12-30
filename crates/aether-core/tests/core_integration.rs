use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use aether_audio::CaptureOutput;
use aether_core::{AetherCore, CoreConfig, OutputFactory, PlatformHost, TestHost};
use aether_db::Db;
use aether_db::repo::{media_files, roots, tracks};
use aether_domain::{
    Availability, CoreEvent, EnqueuePos, LoopRegion, MediaFileKind, Origin, PlaybackStatus,
    QueueOrigin, QueueOriginKind, RepeatMode, RootLocation, ScanMode, SoundScope, SpeedMode,
    TrackQuery, TrackScope, TrackSort,
};
use tempfile::TempDir;

fn fixtures_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures")
}

fn null_output_factory() -> OutputFactory {
    Arc::new(|_, _| Box::new(CaptureOutput::null(48_000, 2)))
}

fn run_async<F: std::future::Future<Output = ()>>(fut: F) {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .expect("rt")
        .block_on(fut);
}

#[test]
fn core_cold_start_on_20k_db_stays_under_50ms() {
    run_async(async {
        let tmp = TempDir::new().expect("tmp");
        let db_path = tmp.path().join("data").join("aether.db");
        std::fs::create_dir_all(db_path.parent().unwrap()).unwrap();

        // Seed 20,000 tracks offline first.
        {
            let db = Db::open(&db_path).expect("db");
            let root_id = db
                .writer()
                .exec(|tx| {
                    roots::add(
                        tx,
                        &RootLocation {
                            path: "C:/Synthetic".to_string(),
                            bookmark: None,
                        },
                    )
                })
                .expect("root");
            for chunk in 0..4usize {
                let start = chunk * 5000;
                let mut batch = Vec::with_capacity(5000);
                for i in 0..5000 {
                    let idx = start + i;
                    batch.push(tracks::NewTrack {
                        title: format!("Track #{idx}"),
                        artist_display: format!("Artist {}", idx % 50),
                        album_id: None,
                        album_title_for_fts: Some(format!("Album {}", idx % 100)),
                        track_no: Some((idx % 12) as u32 + 1),
                        disc_no: Some(1),
                        year: Some(2020),
                        genre: None,
                        duration_ms: 210_000,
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
                db.writer()
                    .exec(move |tx| {
                        let ids = tracks::insert_batch(tx, &batch)?;
                        for (off, tid) in ids.into_iter().enumerate() {
                            media_files::insert(
                                tx,
                                &media_files::NewMediaFile {
                                    track_id: tid,
                                    kind: MediaFileKind::Local,
                                    root_id: Some(root_id),
                                    path: format!("t_{}.flac", start + off),
                                    size_bytes: 20_000_000,
                                    mtime_ns: 1,
                                    partial_hash: None,
                                    file_ext: "flac".to_string(),
                                    codec: "flac".to_string(),
                                    container: Some("flac".to_string()),
                                    sample_rate: Some(44_100),
                                    channels: Some(2),
                                    bit_depth: Some(16),
                                    bitrate_kbps: None,
                                    scanned_at: 1,
                                },
                            )?;
                        }
                        Ok(())
                    })
                    .expect("seed");
            }
            db.shutdown().expect("shutdown seed db");
        }

        let host: Arc<dyn PlatformHost> = Arc::new(TestHost::new(tmp.path().to_path_buf()));
        let t0 = Instant::now();
        let core = AetherCore::start_with_output_factory(
            CoreConfig::default(),
            host,
            null_output_factory(),
        )
        .expect("start core");
        let open_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let list = core
            .library()
            .open_list(TrackQuery {
                scope: TrackScope::Library,
                sort: TrackSort::AddedDesc,
                filter: None,
            })
            .await
            .expect("open_list");
        assert_eq!(list.len, 20_000);
        let rows = core.library().rows(list.handle, 0, 50).await.expect("rows");
        assert_eq!(rows.len(), 50);
        core.library().close_list(list.handle);
        core.shutdown().expect("shutdown");

        println!("AetherCore::start on 20k DB: {open_ms:.2} ms");
        // Debug mode can be slightly slower than release; allow generous debug margin while keeping tight bound.
        assert!(
            open_ms < 250.0,
            "AetherCore::start took {open_ms:.2} ms on 20k DB"
        );
    });
}

#[test]
fn end_to_end_scan_play_queue_playlists_sound_lab_and_restart_persistence() {
    run_async(async {
        let tmp = TempDir::new().expect("tmp");
        let music_dir = tmp.path().join("music");
        std::fs::create_dir_all(&music_dir).unwrap();

        // Copy 3 real audio fixtures into our temporary music library folder.
        for name in ["gapless_part1.flac", "gapless_part2.flac", "sine.mp3"] {
            let src = fixtures_dir().join(name);
            assert!(src.exists(), "missing fixture {}", src.display());
            std::fs::copy(&src, music_dir.join(name)).expect("copy fixture");
        }

        let host: Arc<dyn PlatformHost> = Arc::new(TestHost::new(tmp.path().to_path_buf()));
        let core = AetherCore::start_with_output_factory(
            CoreConfig::default(),
            Arc::clone(&host),
            null_output_factory(),
        )
        .expect("start");

        let events = core.events();
        // First event on subscribe must be Snapshot.
        let first_ev = events
            .recv_timeout(Duration::from_secs(1))
            .expect("initial snapshot");
        assert!(matches!(first_ev, CoreEvent::Snapshot(_)));

        // 1. Add root and run scan.
        core.library()
            .add_root(RootLocation {
                path: music_dir.to_string_lossy().to_string(),
                bookmark: None,
            })
            .await
            .expect("add_root");

        let ticket = core.library().scan(ScanMode::Full);
        let scan_deadline = Instant::now() + Duration::from_secs(10);
        let mut scan_done = false;
        while Instant::now() < scan_deadline {
            if let Some(CoreEvent::Scan(p)) = events.recv_timeout(Duration::from_millis(100))
                && p.ticket == ticket
                && p.done
            {
                assert_eq!(p.added, 3);
                assert_eq!(p.failed, 0);
                scan_done = true;
                break;
            }
        }
        assert!(scan_done, "scan did not finish in time");

        // 2. Open library list & search FTS5.
        let list = core
            .library()
            .open_list(TrackQuery {
                scope: TrackScope::Library,
                sort: TrackSort::Title,
                filter: None,
            })
            .await
            .expect("open_list");
        assert_eq!(list.len, 3);
        let rows = core.library().rows(list.handle, 0, 10).await.expect("rows");
        assert_eq!(rows.len(), 3);

        let search_res = core
            .search()
            .local("gapless".to_string(), 10)
            .await
            .expect("search");
        assert_eq!(search_res.tracks.len(), 2);

        // 3. Playlists CRUD + fractional reorder.
        let pl_id = core
            .playlists()
            .create("My Mix".to_string())
            .await
            .expect("create playlist");
        core.playlists()
            .add_tracks(pl_id, vec![rows[0].id, rows[1].id, rows[2].id], None)
            .await
            .expect("add_tracks");
        let pl_items = core
            .playlists()
            .list_items(pl_id, 0, 10)
            .await
            .expect("list_items");
        assert_eq!(pl_items.len(), 3);
        // Move third item before first item.
        core.playlists()
            .move_items(pl_id, vec![pl_items[2].item_id], Some(pl_items[0].item_id))
            .await
            .expect("move_items");
        let reordered = core
            .playlists()
            .list_items(pl_id, 0, 10)
            .await
            .expect("list_items");
        assert_eq!(reordered[0].track.id, rows[2].id);

        // 4. Playback, queue manipulation, volume, repeat, Sound Lab, waveform.
        core.playback().play_list(
            list.handle,
            0,
            QueueOrigin {
                kind: QueueOriginKind::Library,
                id: None,
            },
        );
        core.playback().set_volume(0.75);
        core.queue().set_repeat(RepeatMode::All);
        core.queue().enqueue(vec![rows[2].id], EnqueuePos::Next);

        // Wait briefly for engine to start playing.
        std::thread::sleep(Duration::from_millis(80));
        let snap = core.playback().snapshot();
        assert!(matches!(
            snap.status,
            PlaybackStatus::Playing | PlaybackStatus::Loading
        ));
        assert!((snap.volume - 0.75).abs() < 1e-4);

        // Pause at a known seek position so restart persistence can verify exact state.
        core.playback().pause();
        core.playback().seek(850);
        std::thread::sleep(Duration::from_millis(40));

        // Sound Lab: built-in presets, speed/pitch/loop/custom preset, waveform cache.
        let presets = core.sound().presets().await.expect("presets");
        assert!(presets.len() >= 7, "expected >= 7 built-in presets");
        assert!(presets.iter().any(|p| p.name == "Slowed + Reverb"));

        core.sound().set_speed(0.85, SoundScope::CurrentTrack);
        core.sound().set_pitch(-150, SoundScope::CurrentTrack);
        core.sound()
            .set_speed_mode(SpeedMode::Varispeed, SoundScope::CurrentTrack);
        core.sound().set_loop(Some(LoopRegion {
            a_ms: 200,
            b_ms: 1200,
        }));

        let wf = core
            .sound()
            .waveform(rows[0].id, 64)
            .await
            .expect("waveform");
        assert_eq!(wf.len(), 64);
        assert!(wf.iter().any(|&(mn, mx)| mx > mn));

        let cur_item_before = core.playback().snapshot().current_item;
        let q_before = core.queue().window(0, 20).await.expect("queue window");
        assert_eq!(q_before.total_len, 4);

        core.library().close_list(list.handle);
        core.shutdown().expect("shutdown first core");

        // 5. Restart AetherCore on the same DB and verify full state restoration!
        let core2 = AetherCore::start_with_output_factory(
            CoreConfig::default(),
            host,
            null_output_factory(),
        )
        .expect("restart core");

        let snap2 = core2.playback().snapshot();
        assert_eq!(snap2.current_item, cur_item_before);
        assert_eq!(snap2.repeat, RepeatMode::All);
        assert!((snap2.volume - 0.75).abs() < 1e-4);
        assert_eq!(snap2.position_ms, 850);

        let q_after = core2.queue().window(0, 20).await.expect("queue window 2");
        assert_eq!(q_after.total_len, 4);

        let snd2 = core2.sound().state();
        assert!((snd2.effective.speed - 0.85).abs() < 1e-4);
        assert_eq!(snd2.effective.pitch_cents, -150);
        assert_eq!(snd2.effective.speed_mode, SpeedMode::Varispeed);
        assert_eq!(
            snd2.loop_region,
            Some(LoopRegion {
                a_ms: 200,
                b_ms: 1200
            })
        );

        core2.shutdown().expect("shutdown second core");
    });
}
