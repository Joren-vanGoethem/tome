//! Books and chapters.

use std::collections::HashMap;
use std::path::Path;
use std::time::Duration;

use anyhow::{Result, bail};
use rusqlite::{OptionalExtension, ToSql, params};

use super::rows::{BOOK_SELECT, CHAPTER_SELECT, book_from_row, chapter_from_row, sort_chapters};
use super::{Database, path_text, prune_orphans, to_ns};
use crate::model::{Book, BookId, BookPosition, Chapter, ChapterId, FileId, UNKNOWN_PERSON};

fn person_or_unknown(value: &str) -> &str {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return UNKNOWN_PERSON;
    }
    trimmed
}

impl Database {
    /// All books with their ordered chapters, hidden ones included.
    /// Books without chapters are skipped.
    pub fn books(&self) -> Result<Vec<Book>> {
        let mut by_book = self.chapters_by_book()?;
        let mut stmt = self.conn.prepare(BOOK_SELECT)?;
        let books = stmt.query_map([], book_from_row)?;
        let mut result = Vec::new();
        for book in books {
            let mut book = book?;
            let Some(chapters) = by_book.remove(&book.id) else {
                continue;
            };
            book.chapters = chapters;
            result.push(book);
        }
        Ok(result)
    }

    /// Every chapter, grouped per book and ordered (one query).
    fn chapters_by_book(&self) -> Result<HashMap<BookId, Vec<Chapter>>> {
        let mut stmt = self.conn.prepare(CHAPTER_SELECT)?;
        let mut by_book: HashMap<BookId, Vec<Chapter>> = HashMap::new();
        for chapter in stmt.query_map([], chapter_from_row)? {
            let chapter = chapter?;
            by_book.entry(chapter.book_id).or_default().push(chapter);
        }
        by_book
            .values_mut()
            .for_each(|chapters| sort_chapters(chapters));
        Ok(by_book)
    }

    pub fn book(&self, id: BookId) -> Result<Option<Book>> {
        let sql = format!("{BOOK_SELECT} WHERE id = ?1");
        let Some(mut book) = self.conn.query_row(&sql, [id], book_from_row).optional()? else {
            return Ok(None);
        };
        book.chapters = self.book_chapters(id)?;
        if book.chapters.is_empty() {
            return Ok(None);
        }
        Ok(Some(book))
    }

    pub(super) fn book_chapters(&self, id: BookId) -> Result<Vec<Chapter>> {
        let sql = format!("{CHAPTER_SELECT} WHERE t.book_id = ?1");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut chapters = stmt
            .query_map([id], chapter_from_row)?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        sort_chapters(&mut chapters);
        Ok(chapters)
    }

    /// Embedded cover bytes.
    pub fn book_cover(&self, id: BookId) -> Result<Option<Vec<u8>>> {
        let cover = self
            .conn
            .query_row("SELECT cover FROM book WHERE id = ?1", [id], |row| {
                row.get(0)
            })
            .optional()?;
        Ok(cover.flatten())
    }

    pub fn set_book_position(&self, id: BookId, position: BookPosition) -> Result<()> {
        self.set_book_column(id, "position", position.to_db())
    }

    pub fn set_book_speed(&self, id: BookId, speed: f32) -> Result<()> {
        self.set_book_column(id, "speed", f64::from(speed))
    }

    /// Unix seconds; 0 removes the book from Recents.
    pub fn set_last_played(&self, id: BookId, unix_secs: i64) -> Result<()> {
        self.set_book_column(id, "last_played", unix_secs)
    }

    pub fn set_book_hidden(&self, id: BookId, hidden: bool) -> Result<()> {
        self.set_book_column(id, "hidden", hidden)
    }

    pub fn set_book_offline(&self, id: BookId, offline: bool) -> Result<()> {
        self.set_book_column(id, "offline", offline)
    }

    pub fn set_book_downloaded(&self, id: BookId, downloaded: bool) -> Result<()> {
        self.set_book_column(id, "downloaded", downloaded)
    }

    /// Stores a corrected author and reader that rescans keep. Blank values
    /// become [`UNKNOWN_PERSON`].
    pub fn set_book_people(&self, id: BookId, author: &str, reader: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE book SET author_edit = ?1, reader_edit = ?2 WHERE id = ?3",
            params![person_or_unknown(author), person_or_unknown(reader), id],
        )?;
        Ok(())
    }

    /// Drops the corrections; the book shows its tag values again.
    pub fn reset_book_people(&self, id: BookId) -> Result<()> {
        self.conn.execute(
            "UPDATE book SET author_edit = NULL, reader_edit = NULL WHERE id = ?1",
            [id],
        )?;
        Ok(())
    }

    /// `column` is always one of the literals above, never user input.
    fn set_book_column(&self, id: BookId, column: &str, value: impl ToSql) -> Result<()> {
        let sql = format!("UPDATE book SET {column} = ?1 WHERE id = ?2");
        self.conn.execute(&sql, params![value, id])?;
        Ok(())
    }

    /// Hides the book if any file exists, otherwise deletes it with
    /// its chapters and files. Clears last-played if it pointed here.
    pub fn remove_book(&self, id: BookId) -> Result<()> {
        let Some(book) = self.book(id)? else {
            return Ok(());
        };
        if self.last_played_book()? == Some(id) {
            self.set_last_played_book(None)?;
        }
        if book.any_file_exists() {
            return self.set_book_hidden(id, true);
        }
        let tx = self.conn.unchecked_transaction()?;
        tx.execute("DELETE FROM book WHERE id = ?1", [id])?;
        prune_orphans(&tx)?;
        tx.commit()?;
        Ok(())
    }

    /// Saves the absolute in-file playback position.
    pub fn set_chapter_position(&self, id: ChapterId, position: Duration) -> Result<()> {
        self.conn.execute(
            "UPDATE track SET position_ns = ?1 WHERE id = ?2",
            params![to_ns(position), id],
        )?;
        Ok(())
    }

    #[cfg(test)]
    pub fn chapter(&self, id: ChapterId) -> Result<Option<Chapter>> {
        let sql = format!("{CHAPTER_SELECT} WHERE t.id = ?1");
        Ok(self
            .conn
            .query_row(&sql, [id], chapter_from_row)
            .optional()?)
    }

    /// Points a chapter at a different file. A renamed file row gets
    /// `modified = 0` so the following scan re-reads it.
    pub fn relocate_chapter(&self, id: ChapterId, new_path: &Path) -> Result<()> {
        let new_text = path_text(new_path)?;
        let tx = self.conn.unchecked_transaction()?;
        let old: Option<FileId> = tx
            .query_row(
                "SELECT file_id FROM track_to_file WHERE track_id = ?1",
                [id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(old) = old else {
            bail!("unknown chapter {id}");
        };
        let existing: Option<FileId> = tx
            .query_row("SELECT id FROM file WHERE path = ?1", [new_text], |r| {
                r.get(0)
            })
            .optional()?;
        match existing {
            Some(target) if target == old => {}
            Some(target) => {
                tx.execute(
                    "UPDATE track_to_file SET file_id = ?1 WHERE track_id = ?2",
                    params![target, id],
                )?;
                prune_orphans(&tx)?;
            }
            None => {
                tx.execute(
                    "UPDATE file SET path = ?1, modified = 0 WHERE id = ?2",
                    params![new_text, old],
                )?;
            }
        }
        tx.commit()?;
        Ok(())
    }
}
