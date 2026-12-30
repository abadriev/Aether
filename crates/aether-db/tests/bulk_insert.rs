use aether_db::Db;
use aether_db::repo::media_files::{self, NewMediaFile};
use aether_db::repo::playlists;
use aether_db::repo::roots;
use aether_db::repo::tracks::{self, NewTrack};
use aether_domain::{
    AudioFormat, Availability, MediaFileKind, Origin, PlaylistKind, RootLocation, TrackQuery,
    TrackScope, TrackSort,
};
use tempfile::tempdir;

#[test]
fn flac_outranks_cached_mp3_and_playlists_reorder_with_fractional_keys() {
    let dir = tempdir().expect("tempdir");
    let db = Db::open(dir.path().join("media.db")).expect("open");

    let (tid1, tid2, pid) = db
        .writer()
        .exec(|tx| {
            let root = roots::add(
                tx,
                &RootLocation {
                    path: "D:/Music".to_string(),
                    bookmark: None,
                },
            )?;
            let t1 = tracks::insert(
                tx,
                &NewTrack {
                    title: "Midnight City".to_string(),
                    artist_display: "M83".to_string(),
                    album_id: None,
                    album_title_for_fts: Some("Hurry Up, We're Dreaming".to_string()),
                    track_no: Some(2),
                    disc_no: Some(1),
                    year: Some(2011),
                    genre: Some("Synthpop".to_string()),
                    duration_ms: 243_000,
                    isrc: Some("FR9W11112345".to_string()),
                    origin: Origin::Deezer,
                    availability: Availability::Offline,
                    in_library: true,
                    artwork_id: None,
                    replaygain_track_db: None,
                    replaygain_album_db: None,
                    now_ms: 1000,
                },
            )?;
            let t2 = tracks::insert(
                tx,
                &NewTrack {
                    title: "Wait".to_string(),
                    artist_display: "M83".to_string(),
                    album_id: None,
                    album_title_for_fts: Some("Hurry Up, We're Dreaming".to_string()),
                    track_no: Some(3),
                    disc_no: Some(1),
                    year: Some(2011),
                    genre: Some("Synthpop".to_string()),
                    duration_ms: 343_000,
                    isrc: None,
                    origin: Origin::Local,
                    availability: Availability::Offline,
                    in_library: true,
                    artwork_id: None,
                    replaygain_track_db: None,
                    replaygain_album_db: None,
                    now_ms: 2000,
                },
            )?;

            // Cached MP3 320 kbps first...
            media_files::insert(
                tx,
                &NewMediaFile {
                    track_id: t1,
                    kind: MediaFileKind::Cached,
                    root_id: None,
                    path: "audio/ab/cd/hash.mp3".to_string(),
                    size_bytes: 9_000_000,
                    mtime_ns: 1,
                    partial_hash: None,
                    file_ext: "mp3".to_string(),
                    codec: "mp3".to_string(),
                    container: Some("mp3".to_string()),
                    sample_rate: Some(44_100),
                    channels: Some(2),
                    bit_depth: None,
                    bitrate_kbps: Some(320),
                    scanned_at: 1000,
                },
            )?;
            // ...then local 24-bit/96kHz FLAC added later.
            media_files::insert(
                tx,
                &NewMediaFile {
                    track_id: t1,
                    kind: MediaFileKind::Local,
                    root_id: Some(root),
                    path: "M83/Midnight City.flac".to_string(),
                    size_bytes: 52_000_000,
                    mtime_ns: 2,
                    partial_hash: Some(vec![1, 2, 3, 4]),
                    file_ext: "flac".to_string(),
                    codec: "flac".to_string(),
                    container: Some("flac".to_string()),
                    sample_rate: Some(96_000),
                    channels: Some(2),
                    bit_depth: Some(24),
                    bitrate_kbps: None,
                    scanned_at: 2000,
                },
            )?;

            let pid = playlists::create(tx, "Night Drive", PlaylistKind::Manual, 2000)?;
            let items = playlists::add_tracks(tx, pid, &[t1, t2], None, 2000)?;
            // Move second item before first item.
            playlists::move_items(tx, pid, &[items[1]], Some(items[0]), 2100)?;
            Ok((t1, t2, pid))
        })
        .expect("setup");

    db.readers()
        .read(|conn| {
            let best = media_files::best_for_track(conn, tid1)?.expect("best file");
            assert_eq!(best.file_ext, "flac");
            assert!(best.is_lossless);
            assert_eq!(best.bit_depth, Some(24));

            let rows = tracks::fetch_rows_by_ids(conn, &[tid1, tid2])?;
            let badge = rows[0].format_badge.as_ref().expect("format badge");
            assert_eq!(badge.format, AudioFormat::Flac);
            assert_eq!(badge.file_ext, "flac");
            assert!(badge.is_lossless);

            let pls = playlists::list(conn)?;
            assert_eq!(pls[0].track_count, 2);
            assert_eq!(pls[0].duration_ms, 586_000);

            let pl_ids = tracks::open_list_ids(
                conn,
                &TrackQuery {
                    scope: TrackScope::Playlist(pid),
                    sort: TrackSort::AddedDesc,
                    filter: None,
                },
            )?;
            assert_eq!(pl_ids, vec![tid2, tid1]);
            Ok(())
        })
        .expect("verify");

    db.shutdown().expect("shutdown");
}
