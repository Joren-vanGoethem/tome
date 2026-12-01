//! Offline-cache rows.

use std::path::{Path, PathBuf};

use anyhow::Result;
use rusqlite::{OptionalExtension, Row, params};

use super::{Database, OfflineEntry, UNDER_PREFIX, prefix_params};
use crate::model::{BookId, FileId};

/// A fresh random cache file name (32 hex digits, 128 random bits).
pub(super) const NEW_CACHE_NAME_SQL: &str = "lower(hex(randomblob(16)))";

const ENTRY_SELECT: &str = "SELECT o.file_id, f.path, o.cached_file, o.copied
 FROM offline_cache o JOIN file f ON f.id = o.file_id";

/// Distinct file ids of book `?1`.
const BOOK_FILES: &str = "SELECT DISTINCT tf.file_id FROM track t
 JOIN track_to_file tf ON tf.track_id = t.id WHERE t.book_id = ?1";

fn entry_from_row(row: &Row<'_>) -> rusqlite::Result<OfflineEntry> {
    Ok(OfflineEntry {
        file_id: row.get(0)?,
        original_path: PathBuf::from(row.get::<_, String>(1)?),
        cached_file: row.get(2)?,
        copied: row.get(3)?,
    })
}

impl Database {
    /// Creates missing entries (copied = false) for every file of the book.
    pub fn create_offline_entries(&self, book: BookId) -> Result<Vec<OfflineEntry>> {
        self.conn.execute(
            &format!(
                "INSERT OR IGNORE INTO offline_cache (file_id, cached_file)
                 SELECT file_id, {NEW_CACHE_NAME_SQL} FROM ({BOOK_FILES})"
            ),
            [book],
        )?;
        self.offline_entries(book)
    }

    pub fn offline_entries(&self, book: BookId) -> Result<Vec<OfflineEntry>> {
        let sql = format!("{ENTRY_SELECT} WHERE o.file_id IN ({BOOK_FILES}) ORDER BY f.path");
        self.query_entries(&sql, params![book])
    }

    pub fn offline_entry_for_file(&self, file: FileId) -> Result<Option<OfflineEntry>> {
        let sql = format!("{ENTRY_SELECT} WHERE o.file_id = ?1");
        Ok(self
            .conn
            .query_row(&sql, [file], entry_from_row)
            .optional()?)
    }

    pub fn mark_offline_copied(&self, file: FileId, copied: bool) -> Result<()> {
        self.conn.execute(
            "UPDATE offline_cache SET copied = ?1 WHERE file_id = ?2",
            params![copied, file],
        )?;
        Ok(())
    }

    /// Deletes the rows and returns them so the caller removes the files.
    pub fn delete_offline_entries(&self, book: BookId) -> Result<Vec<OfflineEntry>> {
        let tx = self.conn.unchecked_transaction()?;
        let entries = self.offline_entries(book)?;
        tx.execute(
            &format!("DELETE FROM offline_cache WHERE file_id IN ({BOOK_FILES})"),
            [book],
        )?;
        tx.commit()?;
        Ok(entries)
    }

    /// Entries of files at or below `path` (storage removal).
    pub fn offline_entries_under(&self, path: &Path) -> Result<Vec<OfflineEntry>> {
        let (exact, prefix) = prefix_params(path)?;
        let sql = format!("{ENTRY_SELECT} WHERE {UNDER_PREFIX}");
        self.query_entries(&sql, params![exact, prefix])
    }

    /// Intended semantics: every file of the book has a copied entry.
    pub fn book_fully_copied(&self, book: BookId) -> Result<bool> {
        let missing: bool = self.conn.query_row(
            "SELECT EXISTS (SELECT 1 FROM track t
               JOIN track_to_file tf ON tf.track_id = t.id
               LEFT JOIN offline_cache o ON o.file_id = tf.file_id
              WHERE t.book_id = ?1 AND COALESCE(o.copied, 0) = 0)",
            [book],
            |row| row.get(0),
        )?;
        Ok(!missing)
    }

    fn query_entries(
        &self,
        sql: &str,
        params: &[&dyn rusqlite::ToSql],
    ) -> Result<Vec<OfflineEntry>> {
        let mut stmt = self.conn.prepare(sql)?;
        let rows = stmt.query_map(params, entry_from_row)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}
