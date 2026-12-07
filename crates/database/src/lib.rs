//! Local-first SQLite storage for the Softfern Tasks desktop application.
//!
//! The desktop app never needs a network connection: every create, edit, and
//! delete goes to this store first. Each row carries `dirty` and `synced`
//! flags and deletions leave tombstones, so the optional synchronization
//! client can later push local changes to the API and merge remote ones.

#![warn(missing_docs)]

mod convert;
mod projects;
mod schema;
mod subtasks;
pub mod sync;
mod tags;
mod tasks;
pub mod transfer;

use std::path::Path;

use rusqlite::Connection;
use softfern_tasks_shared::ValidationErrors;

pub use projects::ProjectDraft;
pub use sync::{EntityKind, PendingChanges, Tombstone};
pub use tags::TagDraft;
pub use tasks::TaskDraft;
pub use transfer::{ExportBundle, ImportMode, ImportSummary};

/// Errors returned by the local store.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// The underlying SQLite call failed.
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    /// Input did not pass validation.
    #[error("{0}")]
    Validation(#[from] ValidationErrors),
    /// The referenced row does not exist.
    #[error("{0} not found")]
    NotFound(&'static str),
    /// A unique constraint would be violated, such as a duplicate tag name.
    #[error("{0}")]
    Conflict(String),
    /// A stored value could not be decoded.
    #[error("corrupt value in column {column}: {value}")]
    Corrupt {
        /// The column holding the value.
        column: &'static str,
        /// The undecodable value.
        value: String,
    },
    /// Import or export data was malformed.
    #[error("invalid data file: {0}")]
    InvalidData(String),
}

/// Result alias for store operations.
pub type DbResult<T> = Result<T, DbError>;

/// A connection to the local task database.
pub struct Database {
    conn: Connection,
}

impl std::fmt::Debug for Database {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Database").finish_non_exhaustive()
    }
}

impl Database {
    /// Opens (creating if necessary) the database at `path` and migrates it.
    pub fn open(path: impl AsRef<Path>) -> DbResult<Self> {
        let path = path.as_ref();
        if let Some(parent) = path.parent()
            && !parent.as_os_str().is_empty()
        {
            std::fs::create_dir_all(parent).map_err(|error| {
                DbError::InvalidData(format!(
                    "could not create data directory {}: {error}",
                    parent.display()
                ))
            })?;
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        Self::configure(conn)
    }

    /// Opens a private in-memory database, mainly for tests.
    pub fn open_in_memory() -> DbResult<Self> {
        Self::configure(Connection::open_in_memory()?)
    }

    fn configure(conn: Connection) -> DbResult<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        let mut database = Self { conn };
        schema::migrate(&mut database.conn)?;
        Ok(database)
    }

    /// The schema version after migrations.
    pub fn schema_version(&self) -> DbResult<i64> {
        Ok(self
            .conn
            .query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }
}

/// Maps a SQLite unique-constraint violation to [`DbError::Conflict`].
fn map_unique(error: rusqlite::Error, message: &str) -> DbError {
    match &error {
        rusqlite::Error::SqliteFailure(failure, _)
            if failure.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_UNIQUE =>
        {
            DbError::Conflict(message.to_owned())
        }
        _ => DbError::Sqlite(error),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrations_are_applied_once_and_persist() {
        let directory = tempfile::tempdir().unwrap();
        let path = directory.path().join("nested").join("tasks.db");
        let version = {
            let database = Database::open(&path).unwrap();
            database.schema_version().unwrap()
        };
        assert!(version >= 1);
        let reopened = Database::open(&path).unwrap();
        assert_eq!(reopened.schema_version().unwrap(), version);
    }
}
