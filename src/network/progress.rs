//! Listening progress shared between a share server and its clients.
//!
//! Both sides keep their own database, so a book is named by the server's
//! id of one of its files, and a chapter by its file and start offset. The
//! newer `last_played` wins; each side applies the other's progress with
//! [`apply`] and describes its own with [`progress_of`].

use std::path::Path;
use std::time::Duration;

use anyhow::Result;
use serde::{Deserialize, Serialize};

use super::protocol::parse_file_id;
use crate::db::Database;
use crate::model::{Book, BookPosition, Chapter};

/// Chapter starts this close count as the same chapter (rounding to ms).
const START_TOLERANCE: Duration = Duration::from_millis(5);

/// Where a listener is in a book.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Place {
    NotStarted,
    Finished,
    Chapter {
        file_id: i64,
        start_ms: u64,
        /// Absolute position inside the file.
        position_ms: u64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RemoteProgress {
    /// The server's id of one of the book's files.
    pub book_file: i64,
    /// Unix seconds; 0 when never played.
    pub last_played: i64,
    pub speed: f32,
    pub place: Place,
}

/// Maps a chapter to the server's id of its file.
pub trait FileIds {
    fn file_id(&self, chapter: &Chapter) -> Option<i64>;
}

/// On the server, database file ids are the served ids.
#[cfg(any(test, not(target_os = "android")))]
pub struct ServerIds;

#[cfg(any(test, not(target_os = "android")))]
impl FileIds for ServerIds {
    fn file_id(&self, chapter: &Chapter) -> Option<i64> {
        Some(chapter.file_id)
    }
}

/// On a client, the served id is part of the file URL.
pub struct ClientIds;

impl FileIds for ClientIds {
    fn file_id(&self, chapter: &Chapter) -> Option<i64> {
        remote_file_id(&chapter.path)
    }
}

/// The served file id in `<share URL>/file/<id>.<ext>`.
pub fn remote_file_id(path: &Path) -> Option<i64> {
    let text = path.to_str()?;
    let (_, segment) = text.rsplit_once("/file/")?;
    parse_file_id(segment)
}

/// Whether the book holds the served file `file_id`.
pub fn holds(book: &Book, ids: &impl FileIds, file_id: i64) -> bool {
    book.chapters
        .iter()
        .any(|c| ids.file_id(c) == Some(file_id))
}

/// The book's progress; `None` when its files have no served id.
pub fn progress_of(book: &Book, ids: &impl FileIds) -> Option<RemoteProgress> {
    let book_file = book.chapters.first().and_then(|c| ids.file_id(c))?;
    let place = match book.position {
        BookPosition::NotStarted => Place::NotStarted,
        BookPosition::Finished => Place::Finished,
        BookPosition::Chapter(_) => {
            let chapter = &book.chapters[book.current_chapter_index()];
            Place::Chapter {
                file_id: ids.file_id(chapter)?,
                start_ms: chapter.start.as_millis() as u64,
                position_ms: chapter.position.as_millis() as u64,
            }
        }
    };
    Some(RemoteProgress {
        book_file,
        last_played: book.last_played,
        speed: book.speed,
        place,
    })
}

/// Stores `progress` for `book` when it is newer than the book's own.
/// Returns whether it was applied.
pub fn apply(
    db: &Database,
    book: &Book,
    ids: &impl FileIds,
    progress: &RemoteProgress,
) -> Result<bool> {
    if progress.last_played <= book.last_played {
        return Ok(false);
    }
    let position = match &progress.place {
        Place::NotStarted => BookPosition::NotStarted,
        Place::Finished => BookPosition::Finished,
        Place::Chapter {
            file_id,
            start_ms,
            position_ms,
        } => {
            let Some(chapter) = find_chapter(book, ids, *file_id, *start_ms) else {
                return Ok(false);
            };
            db.set_chapter_position(chapter.id, Duration::from_millis(*position_ms))?;
            BookPosition::Chapter(chapter.id)
        }
    };
    db.set_book_position(book.id, position)?;
    db.set_book_speed(book.id, progress.speed)?;
    db.set_last_played(book.id, progress.last_played)?;
    Ok(true)
}

fn find_chapter<'a>(
    book: &'a Book,
    ids: &impl FileIds,
    file_id: i64,
    start_ms: u64,
) -> Option<&'a Chapter> {
    let start = Duration::from_millis(start_ms);
    book.chapters
        .iter()
        .find(|c| ids.file_id(c) == Some(file_id) && c.start.abs_diff(start) <= START_TOLERANCE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImportedChapter, ImportedFile};

    fn book_with_chapters(db: &Database, path: &str) -> Book {
        let chapters = (0..3)
            .map(|i| ImportedChapter {
                name: format!("c{i}"),
                number: i + 1,
                start: Duration::from_secs(u64::from(i) * 100),
                length: Duration::from_secs(100),
            })
            .collect();
        let id = db
            .import_file(&ImportedFile {
                path: path.into(),
                modified: 1,
                book_name: "B".into(),
                author: "A".into(),
                reader: "R".into(),
                disc: 1,
                cover: None,
                chapters,
            })
            .unwrap();
        db.book(id).unwrap().unwrap()
    }

    #[test]
    fn newer_progress_moves_the_book_and_older_does_not() {
        let server = Database::open_in_memory().unwrap();
        let client = Database::open_in_memory().unwrap();
        let theirs = book_with_chapters(&server, "/srv/b.m4b");
        let ours = book_with_chapters(&client, "http://h:7878/k/K/file/1.m4b");
        let second = theirs.chapters[1].clone();
        server
            .set_chapter_position(second.id, Duration::from_secs(150))
            .unwrap();
        server
            .set_book_position(theirs.id, BookPosition::Chapter(second.id))
            .unwrap();
        server.set_last_played(theirs.id, 500).unwrap();
        let theirs = server.book(theirs.id).unwrap().unwrap();

        let progress = progress_of(&theirs, &ServerIds).unwrap();
        assert!(holds(&ours, &ClientIds, progress.book_file));
        assert!(apply(&client, &ours, &ClientIds, &progress).unwrap());
        let ours = client.book(ours.id).unwrap().unwrap();
        assert_eq!(ours.current_chapter_index(), 1);
        assert_eq!(ours.progress(), Duration::from_secs(150));
        assert_eq!(ours.last_played, 500);

        // The same progress again is not newer.
        assert!(!apply(&client, &ours, &ClientIds, &progress).unwrap());
    }
}
