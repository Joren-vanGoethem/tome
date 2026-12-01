//! Domain types shared by the database, importer, playback core and UI.

use std::path::{Path, PathBuf};
use std::time::Duration;

pub type BookId = i64;
pub type ChapterId = i64;
pub type StorageId = i64;
pub type FileId = i64;

/// Author or reader shown when neither the tags nor the user name one.
pub const UNKNOWN_PERSON: &str = "Unknown";

/// Where a book stands. The database stores `0`, `-1` or the
/// current chapter id.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BookPosition {
    #[default]
    NotStarted,
    Finished,
    Chapter(ChapterId),
}

impl BookPosition {
    pub fn from_db(value: i64) -> Self {
        match value {
            0 => BookPosition::NotStarted,
            -1 => BookPosition::Finished,
            id => BookPosition::Chapter(id),
        }
    }

    pub fn to_db(self) -> i64 {
        match self {
            BookPosition::NotStarted => 0,
            BookPosition::Finished => -1,
            BookPosition::Chapter(id) => id,
        }
    }
}

/// One playable chapter: a whole file, or a span of a multi-chapter file.
#[derive(Debug, Clone, PartialEq)]
pub struct Chapter {
    pub id: ChapterId,
    pub book_id: BookId,
    /// Raw name; may be empty, see [`Chapter::display_name`].
    pub name: String,
    pub number: u32,
    pub disc: u32,
    pub file_id: FileId,
    pub path: PathBuf,
    /// Offset of the chapter inside its file.
    pub start: Duration,
    pub length: Duration,
    /// Saved playback position, absolute inside the file.
    pub position: Duration,
}

impl Chapter {
    pub fn end(&self) -> Duration {
        self.start + self.length
    }

    /// Position relative to the chapter start, never negative.
    pub fn relative_position(&self) -> Duration {
        self.position.saturating_sub(self.start)
    }

    /// An empty name shows as "Chapter {number}".
    pub fn display_name(&self) -> String {
        if self.name.trim().is_empty() {
            return format!("Chapter {}", self.number);
        }
        self.name.clone()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Book {
    pub id: BookId,
    pub name: String,
    /// Stored author column. Use [`Book::author_for`] to honour the
    /// swap-author-reader setting.
    pub author: String,
    pub reader: String,
    pub position: BookPosition,
    pub speed: f32,
    /// Unix seconds; 0 = never played / removed from Recents.
    pub last_played: i64,
    pub offline: bool,
    pub downloaded: bool,
    pub hidden: bool,
    /// The author or reader was corrected in Tome; rescans keep the change.
    pub people_edited: bool,
    /// Ordered by disc, number, natural name. Never empty.
    pub chapters: Vec<Chapter>,
}

impl Book {
    pub fn author_for(&self, swap: bool) -> &str {
        if swap {
            return &self.reader;
        }
        &self.author
    }

    pub fn reader_for(&self, swap: bool) -> &str {
        if swap {
            return &self.author;
        }
        &self.reader
    }

    pub fn duration(&self) -> Duration {
        self.chapters.iter().map(|c| c.length).sum()
    }

    /// Index of the current chapter; the first chapter unless the position
    /// names an existing chapter.
    pub fn current_chapter_index(&self) -> usize {
        let BookPosition::Chapter(id) = self.position else {
            return 0;
        };
        self.chapters.iter().position(|c| c.id == id).unwrap_or(0)
    }

    pub fn chapter_index(&self, id: ChapterId) -> Option<usize> {
        self.chapters.iter().position(|c| c.id == id)
    }

    /// Listened time in media time.
    pub fn progress(&self) -> Duration {
        match self.position {
            BookPosition::NotStarted => Duration::ZERO,
            BookPosition::Finished => self.duration(),
            BookPosition::Chapter(_) => self.chapter_progress(),
        }
    }

    fn chapter_progress(&self) -> Duration {
        let index = self.current_chapter_index();
        let before: Duration = self.chapters[..index].iter().map(|c| c.length).sum();
        before + self.chapters[index].relative_position()
    }

    /// Fraction 0.0..=1.0 for progress rings and bars.
    pub fn progress_fraction(&self) -> f32 {
        let total = self.duration().as_secs_f64();
        if total < 1.0 {
            return 0.0;
        }
        (self.progress().as_secs_f64() / total).clamp(0.0, 1.0) as f32
    }

    pub fn first_existing_file(&self) -> Option<&Path> {
        self.chapters
            .iter()
            .map(|c| c.path.as_path())
            .find(|p| crate::network::exists(p))
    }

    pub fn any_file_exists(&self) -> bool {
        self.first_existing_file().is_some()
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Storage {
    pub id: StorageId,
    pub path: PathBuf,
    pub default: bool,
    pub external: bool,
}

/// One chapter as the importer read it from a file.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedChapter {
    pub name: String,
    pub number: u32,
    pub start: Duration,
    pub length: Duration,
}

/// Everything the importer learned about one audio file.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedFile {
    pub path: PathBuf,
    /// File mtime, unix seconds.
    pub modified: i64,
    pub book_name: String,
    pub author: String,
    pub reader: String,
    pub disc: u32,
    /// Embedded cover image bytes, if any.
    pub cover: Option<Vec<u8>>,
    /// At least one chapter.
    pub chapters: Vec<ImportedChapter>,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chapter(id: ChapterId, start: u64, length: u64, position: u64) -> Chapter {
        Chapter {
            id,
            book_id: 1,
            name: String::new(),
            number: id as u32,
            disc: 1,
            file_id: 1,
            path: PathBuf::from("/nonexistent"),
            start: Duration::from_secs(start),
            length: Duration::from_secs(length),
            position: Duration::from_secs(position),
        }
    }

    fn book(position: BookPosition) -> Book {
        Book {
            id: 1,
            name: "b".into(),
            author: "a".into(),
            reader: "r".into(),
            position,
            speed: 1.0,
            last_played: 0,
            offline: false,
            downloaded: false,
            hidden: false,
            people_edited: false,
            chapters: vec![chapter(1, 0, 10, 0), chapter(2, 10, 40, 42)],
        }
    }

    #[test]
    fn progress_follows_position_rules() {
        assert_eq!(book(BookPosition::NotStarted).progress(), Duration::ZERO);
        assert_eq!(
            book(BookPosition::Finished).progress(),
            Duration::from_secs(50)
        );
        assert_eq!(
            book(BookPosition::Chapter(2)).progress(),
            Duration::from_secs(42)
        );
        assert_eq!(book(BookPosition::Chapter(99)).current_chapter_index(), 0);
    }

    #[test]
    fn empty_chapter_name_falls_back_to_number() {
        assert_eq!(chapter(3, 0, 1, 0).display_name(), "Chapter 3");
    }

    #[test]
    fn position_roundtrips_through_db_value() {
        for p in [
            BookPosition::NotStarted,
            BookPosition::Finished,
            BookPosition::Chapter(7),
        ] {
            assert_eq!(BookPosition::from_db(p.to_db()), p);
        }
    }
}
