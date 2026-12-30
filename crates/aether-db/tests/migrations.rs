use aether_db::Db;
use aether_db::migrate::CURRENT_SCHEMA_VERSION;
use aether_db::repo::playback_state;
use tempfile::tempdir;

#[test]
fn migration_verifies_sqlite_version_fts5_and_idempotency() {
    let dir = tempdir().expect("tempdir");
    let db_path = dir.path().join("aether.db");

    let db = Db::open(&db_path).expect("open db");
    let version = db.sqlite_version().to_string();
    let parts: Vec<u32> = version
        .split('.')
        .take(2)
        .map(|s| s.parse().expect("numeric version"))
        .collect();
    assert!(
        (parts[0], parts[1]) >= (3, 43),
        "bundled SQLite {version} must be >= 3.43 for contentless_delete"
    );

    db.readers()
        .read(|conn| {
            let user_ver: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;
            assert_eq!(user_ver, CURRENT_SCHEMA_VERSION);

            let journal: String = conn.pragma_query_value(None, "journal_mode", |r| r.get(0))?;
            assert_eq!(journal.to_ascii_lowercase(), "wal");

            let state = playback_state::load(conn)?;
            assert_eq!(state.position_ms, 0);
            assert!((state.volume - 1.0).abs() < f32::EPSILON);
            Ok(())
        })
        .expect("read checks");

    db.shutdown().expect("shutdown");

    // Reopening an already-migrated DB must be idempotent.
    let db2 = Db::open(&db_path).expect("reopen db");
    db2.shutdown().expect("shutdown 2");
}
