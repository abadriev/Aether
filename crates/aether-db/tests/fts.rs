use aether_db::Db;
use aether_db::repo::tracks::{self, NewTrack};
use aether_domain::{Availability, Origin};
use tempfile::tempdir;

fn sample_track(title: &str, artist: &str, album: Option<&str>) -> NewTrack {
    NewTrack {
        title: title.to_string(),
        artist_display: artist.to_string(),
        album_id: None,
        album_title_for_fts: album.map(str::to_string),
        track_no: None,
        disc_no: None,
        year: Some(2003),
        genre: None,
        duration_ms: 187_000,
        isrc: None,
        origin: Origin::Local,
        availability: Availability::Offline,
        in_library: true,
        artwork_id: None,
        replaygain_track_db: None,
        replaygain_album_db: None,
        now_ms: 1_700_000_000_000,
    }
}

#[test]
fn fts_prefix_cyrillic_diacritics_bm25_and_delete() {
    let dir = tempdir().expect("tempdir");
    let db = Db::open(dir.path().join("fts.db")).expect("open");

    let (id_numb, id_elka, id_beyonce) = db
        .writer()
        .exec(|tx| {
            let a = tracks::insert(tx, &sample_track("Numb", "Linkin Park", Some("Meteora")))?;
            let b = tracks::insert(
                tx,
                &sample_track("Прованс", "Ёлка", Some("Точки расставлены")),
            )?;
            let c = tracks::insert(
                tx,
                &sample_track("Halo", "Beyoncé", Some("I Am... Sasha Fierce")),
            )?;
            Ok((a, b, c))
        })
        .expect("insert");

    db.readers()
        .read(|conn| {
            // Prefix match across artist + title.
            let res = tracks::search_track_ids_fts(conn, "lin nu", 10)?;
            assert_eq!(res, vec![id_numb]);

            // Cyrillic `е` matches `Ёлка`.
            let res_ru = tracks::search_track_ids_fts(conn, "елк пров", 10)?;
            assert_eq!(res_ru, vec![id_elka]);

            // Stripped Latin diacritics match `Beyoncé`.
            let res_lat = tracks::search_track_ids_fts(conn, "beyonc hal", 10)?;
            assert_eq!(res_lat, vec![id_beyonce]);

            // Malicious FTS syntax characters must never error.
            let res_safe = tracks::search_track_ids_fts(conn, "\"\" *** OR NEAR(a, b)", 10)?;
            assert!(res_safe.is_empty());
            Ok(())
        })
        .expect("fts queries");

    // Delete uses contentless_delete = 1 and removes the track from FTS immediately.
    db.writer()
        .exec(move |tx| tracks::delete(tx, id_numb))
        .expect("delete");

    db.readers()
        .read(|conn| {
            let after = tracks::search_track_ids_fts(conn, "numb", 10)?;
            assert!(after.is_empty());
            Ok(())
        })
        .expect("post-delete check");

    db.shutdown().expect("shutdown");
}
