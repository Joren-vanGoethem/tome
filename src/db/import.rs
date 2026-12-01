//! Writing one imported file.

use std::path::PathBuf;
use std::time::Duration;

use anyhow::{Result, bail};
use rusqlite::{Connection, OptionalExtension, params};

use super::offline::NEW_CACHE_NAME_SQL;
use super::{Database, path_text, prune_orphans, to_ns};
use crate::model::{BookId, BookPosition, FileId, ImportedFile};

/// What to restore after a file's chapters were replaced.
#[derive(Debug, Clone, Copy, PartialEq)]
enum SavedProgress {
    NotStarted,
    /// A finished book stays finished.
    Finished,
    Listened(Duration),
}

const UPSERT_BOOK: &str = "
INSERT INTO book (name, name_key, author, reader, cover) VALUES (?1, ?2, ?3, ?4, ?5)
ON CONFLICT (name_key) DO UPDATE SET
    name = excluded.name,
    author = excluded.author,
    reader = excluded.reader,
    cover = COALESCE(excluded.cover, book.cover)
RETURNING id";

const UPSERT_FILE: &str = "
INSERT INTO file (path, modified) VALUES (?1, ?2)
ON CONFLICT (path) DO UPDATE SET modified = excluded.modified
RETURNING id";

/// Other books whose current chapter is about to disappear restart.
const RESET_OTHER_BOOKS: &str = "UPDATE book SET position = 0
 WHERE id != ?2 AND position IN (SELECT track_id FROM track_to_file WHERE file_id = ?1)";

const DELETE_FILE_TRACKS: &str =
    "DELETE FROM track WHERE id IN (SELECT track_id FROM track_to_file WHERE file_id = ?1)";

const INSERT_TRACK: &str = "INSERT INTO track (book_id, name, number, disc, length_ns, position_ns)
 VALUES (?1, ?2, ?3, ?4, ?5, ?6)";

const INSERT_LINK: &str = "INSERT INTO track_to_file (track_id, file_id, start_ns)
 VALUES (last_insert_rowid(), ?1, ?2)";

impl Database {
    /// Writes one imported file in a single transaction: finds or creates
    /// the book (case-insensitive name), updates author/reader and the cover
    /// (keeping the old cover when the file has none), replaces the file's
    /// chapters and preserves the book's progress (keeping finished
    /// books finished).
    pub fn import_file(&self, file: &ImportedFile) -> Result<BookId> {
        if file.chapters.is_empty() {
            bail!("{} has no chapters", file.path.display());
        }
        let path = path_text(&file.path)?;
        let tx = self.conn.unchecked_transaction()?;
        let key = book_key(file);
        let saved = self.saved_progress(&key)?;
        let book_id = upsert_book(&tx, file, &key)?;
        let file_id: FileId =
            tx.query_row(UPSERT_FILE, params![path, file.modified], |row| row.get(0))?;
        tx.execute(RESET_OTHER_BOOKS, params![file_id, book_id])?;
        tx.execute(DELETE_FILE_TRACKS, [file_id])?;
        insert_chapters(&tx, book_id, file_id, file)?;
        requeue_offline(&tx, book_id, file_id)?;
        self.restore_progress(book_id, saved)?;
        prune_orphans(&tx)?;
        tx.commit()?;
        Ok(book_id)
    }

    /// Drops the chapters of files that disappeared (from a network share),
    /// reusing the per-file delete of [`Self::import_file`]; books left
    /// without chapters go too.
    pub fn remove_files(&self, paths: &[PathBuf]) -> Result<()> {
        let tx = self.conn.unchecked_transaction()?;
        for path in paths {
            let id: Option<FileId> = tx
                .query_row(
                    "SELECT id FROM file WHERE path = ?1",
                    [path_text(path)?],
                    |row| row.get(0),
                )
                .optional()?;
            if let Some(id) = id {
                tx.execute(DELETE_FILE_TRACKS, [id])?;
            }
        }
        prune_orphans(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// The path of a file by id; the share server serves only these.
    #[cfg(not(target_os = "android"))]
    pub fn file_path(&self, id: FileId) -> Result<Option<PathBuf>> {
        let path: Option<String> = self
            .conn
            .query_row("SELECT path FROM file WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(path.map(PathBuf::from))
    }

    fn saved_progress(&self, key: &str) -> Result<SavedProgress> {
        let id: Option<BookId> = self
            .conn
            .query_row("SELECT id FROM book WHERE name_key = ?1", [key], |row| {
                row.get(0)
            })
            .optional()?;
        let Some(book) = id.map(|id| self.book(id)).transpose()?.flatten() else {
            return Ok(SavedProgress::NotStarted);
        };
        Ok(match book.position {
            BookPosition::NotStarted => SavedProgress::NotStarted,
            BookPosition::Finished => SavedProgress::Finished,
            BookPosition::Chapter(_) => SavedProgress::Listened(book.progress()),
        })
    }

    /// Finds the chapter containing the saved offset and points the book at
    /// it; the book restarts when no chapter contains it.
    fn restore_progress(&self, book_id: BookId, saved: SavedProgress) -> Result<()> {
        let SavedProgress::Listened(listened) = saved else {
            return Ok(());
        };
        let mut completed = Duration::ZERO;
        for chapter in self.book_chapters(book_id)? {
            if listened < completed + chapter.length {
                let position = chapter.start + (listened - completed);
                self.set_chapter_position(chapter.id, position)?;
                return self.set_book_position(book_id, BookPosition::Chapter(chapter.id));
            }
            completed += chapter.length;
        }
        self.set_book_position(book_id, BookPosition::NotStarted)
    }
}

/// Books match by case-insensitive name; a book from a network share only
/// matches books from the same share, so a local copy of the same title
/// keeps its own chapters.
fn book_key(file: &ImportedFile) -> String {
    let name = file.book_name.to_lowercase();
    match crate::network::share_root(&file.path) {
        Some(root) => format!("{name}\u{1f}{root}"),
        None => name,
    }
}

fn upsert_book(conn: &Connection, file: &ImportedFile, key: &str) -> Result<BookId> {
    let id = conn.query_row(
        UPSERT_BOOK,
        params![file.book_name, key, file.author, file.reader, file.cover],
        |row| row.get(0),
    )?;
    Ok(id)
}

/// One track + file link per chapter; a chapter starts at its beginning.
fn insert_chapters(
    conn: &Connection,
    book_id: BookId,
    file_id: FileId,
    file: &ImportedFile,
) -> Result<()> {
    let mut track = conn.prepare_cached(INSERT_TRACK)?;
    let mut link = conn.prepare_cached(INSERT_LINK)?;
    for chapter in &file.chapters {
        let start = to_ns(chapter.start);
        track.execute(params![
            book_id,
            chapter.name,
            chapter.number,
            file.disc,
            to_ns(chapter.length),
            start
        ])?;
        link.execute(params![file_id, start])?;
    }
    Ok(())
}

/// A changed file must be copied again; an offline book also gets
/// entries for new files and is no longer fully downloaded.
fn requeue_offline(conn: &Connection, book_id: BookId, file_id: FileId) -> Result<()> {
    conn.execute(
        "UPDATE offline_cache SET copied = 0 WHERE file_id = ?1",
        [file_id],
    )?;
    conn.execute(
        &format!(
            "INSERT OR IGNORE INTO offline_cache (file_id, cached_file)
             SELECT ?1, {NEW_CACHE_NAME_SQL} FROM book WHERE id = ?2 AND offline = 1"
        ),
        params![file_id, book_id],
    )?;
    conn.execute(
        "UPDATE book SET downloaded = 0 WHERE id = ?1 AND offline = 1",
        [book_id],
    )?;
    Ok(())
}
