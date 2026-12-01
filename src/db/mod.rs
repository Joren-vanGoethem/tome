//! SQLite persistence. One [`Database`] per thread: the UI thread
//! owns one, each background worker opens its own connection to the same
//! file (WAL mode makes that safe).
//!
//! The public methods are split over submodules by topic: `books`
//! (books and chapters), `storage`, `import` and `offline`.

mod books;
mod import;
mod offline;
mod rows;
mod schema;
mod storage;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Result, anyhow};
use rusqlite::{Connection, OptionalExtension, params};

use crate::model::{BookId, FileId};

/// A row of the offline cache.
#[derive(Debug, Clone, PartialEq)]
pub struct OfflineEntry {
    pub file_id: FileId,
    pub original_path: PathBuf,
    /// File name inside the offline cache directory (a UUID).
    pub cached_file: String,
    pub copied: bool,
}

pub struct Database {
    conn: Connection,
}

/// Removes files no chapter uses and books without chapters.
/// `app_state.last_played_book` is cleared by its `ON DELETE SET NULL`.
const PRUNE_ORPHANS: &str = "
DELETE FROM file WHERE id NOT IN (SELECT file_id FROM track_to_file);
DELETE FROM book WHERE id NOT IN (SELECT book_id FROM track);
";

/// Startup cleanup; tracks without a file link are dropped too.
const CLEAN_BOOKS: &str = "
DELETE FROM track WHERE id NOT IN (SELECT track_id FROM track_to_file);
UPDATE book SET position = 0
 WHERE position > 0
   AND position NOT IN (SELECT id FROM track WHERE track.book_id = book.id);
";

impl Database {
    /// Opens (creating if needed) the database file and applies the schema.
    /// The startup cleanup is separate: call
    /// [`Database::clean_books`] once at app start.
    pub fn open(path: &Path) -> Result<Self> {
        Self::prepared(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::prepared(Connection::open_in_memory()?)
    }

    fn prepared(conn: Connection) -> Result<Self> {
        schema::prepare(&conn)?;
        Ok(Self { conn })
    }

    /// Startup cleanup.
    pub fn clean_books(&self) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        tx.execute_batch(CLEAN_BOOKS)?;
        tx.execute_batch(PRUNE_ORPHANS)?;
        tx.commit()?;
        Ok(())
    }

    pub fn last_played_book(&self) -> Result<Option<BookId>> {
        let id = self
            .conn
            .query_row(
                "SELECT last_played_book FROM app_state WHERE id = 1",
                [],
                |row| row.get(0),
            )
            .optional()?;
        Ok(id.flatten())
    }

    pub fn set_last_played_book(&self, id: Option<BookId>) -> Result<()> {
        self.conn.execute(
            "UPDATE app_state SET last_played_book = ?1 WHERE id = 1",
            params![id],
        )?;
        Ok(())
    }

    /// Stored mtime of a known file; `None` if the file is unknown.
    #[cfg(test)]
    pub fn file_modified(&self, path: &Path) -> Result<Option<i64>> {
        let modified = self
            .conn
            .query_row(
                "SELECT modified FROM file WHERE path = ?1",
                [path_text(path)?],
                |row| row.get(0),
            )
            .optional()?;
        Ok(modified)
    }

    /// Stored mtimes of every known file in one query (batch form of
    /// [`Database::file_modified`] for scans).
    pub fn file_modifications(&self) -> Result<HashMap<PathBuf, i64>> {
        let mut stmt = self.conn.prepare("SELECT path, modified FROM file")?;
        let rows = stmt.query_map([], |row| {
            Ok((PathBuf::from(row.get::<_, String>(0)?), row.get(1)?))
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn prune_orphans(conn: &Connection) -> Result<()> {
    conn.execute_batch(PRUNE_ORPHANS)?;
    Ok(())
}

/// Paths are stored as text; non-UTF-8 paths are rejected.
pub(crate) fn path_text(path: &Path) -> Result<&str> {
    path.to_str()
        .ok_or_else(|| anyhow!("path is not valid UTF-8: {}", path.display()))
}

/// `(exact, directory prefix)` used to match a path and everything below it
/// with `path = ?exact OR substr(path, 1, length(?prefix)) = ?prefix`.
fn prefix_params(path: &Path) -> Result<(String, String)> {
    let exact = path_text(path)?.to_string();
    if exact.ends_with('/') {
        return Ok((exact.clone(), exact));
    }
    let prefix = format!("{exact}/");
    Ok((exact, prefix))
}

/// SQL condition for [`prefix_params`] on column `f.path`, params ?1/?2.
const UNDER_PREFIX: &str = "(f.path = ?1 OR substr(f.path, 1, length(?2)) = ?2)";

fn to_ns(value: Duration) -> i64 {
    i64::try_from(value.as_nanos()).unwrap_or(i64::MAX)
}

fn from_ns(value: i64) -> Duration {
    Duration::from_nanos(u64::try_from(value).unwrap_or(0))
}
