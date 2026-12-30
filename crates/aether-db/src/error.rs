use aether_domain::CoreError;
use thiserror::Error;

pub type DbResult<T> = Result<T, DbError>;

#[derive(Debug, Error)]
pub enum DbError {
    #[error("sqlite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("i/o error: {0}")]
    Io(String),
    #[error("unsupported sqlite runtime: {0}")]
    UnsupportedRuntime(String),
    #[error("invalid data in database: {0}")]
    CorruptData(String),
    #[error("not found")]
    NotFound,
    #[error("query interrupted")]
    Interrupted,
    #[error("database writer shut down")]
    WriterClosed,
}

impl From<DbError> for CoreError {
    fn from(err: DbError) -> Self {
        match err {
            DbError::NotFound => CoreError::NotFound,
            DbError::Interrupted => CoreError::Cancelled,
            DbError::Io(msg) => CoreError::Io(msg),
            other => CoreError::Db(other.to_string()),
        }
    }
}

pub(crate) fn map_rusqlite_err(err: rusqlite::Error) -> DbError {
    if let rusqlite::Error::SqliteFailure(ref f, _) = err
        && f.code == rusqlite::ErrorCode::OperationInterrupted
    {
        return DbError::Interrupted;
    }
    if matches!(err, rusqlite::Error::QueryReturnedNoRows) {
        return DbError::NotFound;
    }
    DbError::Sqlite(err)
}
