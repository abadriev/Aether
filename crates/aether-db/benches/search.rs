use aether_db::Db;
use aether_db::repo::tracks::{self, NewTrack};
use aether_domain::{Availability, Origin};
use criterion::{Criterion, criterion_group, criterion_main};
use tempfile::tempdir;

fn seed_50k(db: &Db) {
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
    ];
    let albums = [
        "Meteora",
        "Discovery",
        "OK Computer",
        "Группа крови",
        "Точки расставлены",
        "Selected Ambient Works",
        "Music Has the Right to Children",
        "Untrue",
        "Mezzanine",
        "Dummy",
    ];
    let words = [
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
    ];

    let batch_size = 2000;
    for chunk in 0..(50_000 / batch_size) {
        let mut batch = Vec::with_capacity(batch_size);
        for j in 0..batch_size {
            let idx = chunk * batch_size + j;
            let a = artists[idx % artists.len()];
            let al = albums[(idx / 3) % albums.len()];
            let w1 = words[idx % words.len()];
            let w2 = words[(idx / 7) % words.len()];
            batch.push(NewTrack {
                title: format!("{w1} {w2} #{idx}"),
                artist_display: a.to_string(),
                album_id: None,
                album_title_for_fts: Some(al.to_string()),
                track_no: Some((idx % 16) as u32 + 1),
                disc_no: Some(1),
                year: Some(1995 + (idx % 30) as i32),
                genre: None,
                duration_ms: 180_000 + (idx % 120) as u32 * 1000,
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
                tracks::insert_batch(tx, &batch)?;
                Ok(())
            })
            .expect("seed batch");
    }
}

fn bench_fts_prefix_50k(c: &mut Criterion) {
    let dir = tempdir().expect("tempdir");
    let db = Db::open(dir.path().join("bench.db")).expect("open");
    seed_50k(&db);

    c.bench_function("fts_prefix_search_50k", |b| {
        b.iter(|| {
            db.readers()
                .read(|conn| {
                    let ids = tracks::search_track_ids_fts(conn, "lin mid", 50)?;
                    std::hint::black_box(ids);
                    Ok(())
                })
                .expect("search")
        });
    });

    db.shutdown().expect("shutdown");
}

criterion_group!(benches, bench_fts_prefix_50k);
criterion_main!(benches);
