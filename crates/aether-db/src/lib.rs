pub mod connection;
pub mod error;
pub mod fts;
pub mod migrate;
pub mod readers;
pub mod repo;
pub mod writer;

use std::path::Path;

pub use error::{DbError, DbResult};
pub use readers::DbReaders;
pub use rusqlite::Transaction;
pub use writer::{DbWriter, WriterConfig};

/// Owns the dedicated SQLite writer thread and read-only connection pool.
pub struct Db {
    writer: DbWriter,
    readers: DbReaders,
    sqlite_version: String,
}

impl Db {
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        Self::open_with_config(path, WriterConfig::default(), 3)
    }

    pub fn open_with_config(
        path: impl AsRef<Path>,
        writer_cfg: WriterConfig,
        reader_count: usize,
    ) -> DbResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|e| DbError::Io(e.to_string()))?;
        }

        let mut write_conn = connection::open_write(path)?;
        let sqlite_version = connection::verify_runtime_capabilities(&write_conn)?;
        migrate::migrate(&mut write_conn)?;

        let writer = DbWriter::spawn(write_conn, writer_cfg)?;
        let readers = DbReaders::open(path, reader_count.clamp(1, 8))?;

        Ok(Self {
            writer,
            readers,
            sqlite_version,
        })
    }

    pub fn writer(&self) -> &DbWriter {
        &self.writer
    }

    pub fn readers(&self) -> &DbReaders {
        &self.readers
    }

    pub fn sqlite_version(&self) -> &str {
        &self.sqlite_version
    }

    pub fn shutdown(self) -> DbResult<()> {
        drop(self.readers);
        self.writer.shutdown()
    }
}
