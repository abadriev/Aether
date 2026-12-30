use std::path::Path;

use rusqlite::{Connection, OpenFlags};

use crate::error::{DbError, DbResult};

const MIN_SQLITE_VERSION: (u32, u32, u32) = (3, 43, 0);

pub fn open_write(path: &Path) -> DbResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_CREATE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    configure_connection(&conn, false)?;
    Ok(conn)
}

pub fn open_read_only(path: &Path) -> DbResult<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let conn = Connection::open_with_flags(path, flags)?;
    configure_connection(&conn, true)?;
    Ok(conn)
}

pub fn configure_connection(conn: &Connection, read_only: bool) -> DbResult<()> {
    let pragmas = if read_only {
        "
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 2000;
        PRAGMA cache_size = -8000;
        PRAGMA temp_store = MEMORY;
        PRAGMA mmap_size = 67108864;
        PRAGMA query_only = ON;
        "
    } else {
        "
        PRAGMA journal_mode = WAL;
        PRAGMA synchronous = NORMAL;
        PRAGMA foreign_keys = ON;
        PRAGMA busy_timeout = 2000;
        PRAGMA cache_size = -8000;
        PRAGMA temp_store = MEMORY;
        PRAGMA mmap_size = 67108864;
        "
    };
    conn.execute_batch(pragmas)?;
    Ok(())
}

/// Verifies bundled SQLite is >= 3.43.0 (required for FTS5 `contentless_delete = 1`) and has FTS5.
pub fn verify_runtime_capabilities(conn: &Connection) -> DbResult<String> {
    let version: String = conn.query_row("SELECT sqlite_version()", [], |r| r.get(0))?;
    let parsed = parse_version(&version).ok_or_else(|| {
        DbError::UnsupportedRuntime(format!("unparseable sqlite version: {version}"))
    })?;
    if parsed < MIN_SQLITE_VERSION {
        return Err(DbError::UnsupportedRuntime(format!(
            "sqlite {version} < required {}.{}.{}",
            MIN_SQLITE_VERSION.0, MIN_SQLITE_VERSION.1, MIN_SQLITE_VERSION.2
        )));
    }

    let has_fts5: i64 = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM pragma_compile_options WHERE compile_options = 'ENABLE_FTS5')",
        [],
        |r| r.get(0),
    )?;
    if has_fts5 != 1 {
        return Err(DbError::UnsupportedRuntime(
            "sqlite compiled without ENABLE_FTS5".to_string(),
        ));
    }

    Ok(version)
}

fn parse_version(v: &str) -> Option<(u32, u32, u32)> {
    let mut parts = v.split('.');
    let major = parts.next()?.parse().ok()?;
    let minor = parts.next()?.parse().ok()?;
    let patch = parts.next().unwrap_or("0").parse().ok()?;
    Some((major, minor, patch))
}
