use rusqlite::Connection;

use crate::error::{DbError, DbResult};

const MIGRATIONS: &[(i32, &str)] = &[(1, include_str!("../migrations/0001_init.sql"))];

pub const CURRENT_SCHEMA_VERSION: i32 = 1;

pub fn migrate(conn: &mut Connection) -> DbResult<()> {
    let mut version: i32 = conn.pragma_query_value(None, "user_version", |r| r.get(0))?;

    if version > CURRENT_SCHEMA_VERSION {
        return Err(DbError::UnsupportedRuntime(format!(
            "database schema version {version} is newer than supported {CURRENT_SCHEMA_VERSION}"
        )));
    }

    for &(target_version, sql) in MIGRATIONS {
        if version < target_version {
            let tx = conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", target_version)?;
            tx.commit()?;
            version = target_version;
        }
    }

    Ok(())
}
