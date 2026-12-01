//! Loading books and chapters and
//! persisting positions.

use std::path::PathBuf;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use super::{Player, PlayerEvent, navigation};
use crate::audio::EngineCommand;
use crate::model::{Book, BookId, BookPosition, ChapterId};

/// A loaded chapter seeks only when the engine is this far off.
const SEEK_THRESHOLD: Duration = Duration::from_secs(1);

/// Logs a failed database write; playback goes on regardless.
pub(super) fn log_db(result: anyhow::Result<()>, what: &str) {
    if let Err(error) = result {
        log::error!("cannot {what}: {error:#}");
    }
}

fn unix_now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs() as i64)
}

impl Player {
    /// A playable book (with chapters); `None` when missing. Read errors
    /// are logged and reported as `Err(())` so callers keep their state.
    fn fetch_book(&self, id: BookId) -> Result<Option<Book>, ()> {
        match self.db.book(id) {
            Ok(book) => Ok(book.filter(|b| !b.chapters.is_empty())),
            Err(error) => {
                log::error!("cannot load book {id}: {error:#}");
                Err(())
            }
        }
    }

    /// Makes `id` the current book (no-op when it already is) and, when
    /// `stamp`, `last_played`. Restoring the book at launch does not stamp:
    /// `last_played` decides which device's progress wins a network sync.
    /// Returns false when the book does not exist.
    pub(super) fn load_book(&mut self, id: BookId, stamp: bool) -> bool {
        if self.book_id() == Some(id) {
            return true;
        }
        let Ok(Some(mut book)) = self.fetch_book(id) else {
            return false;
        };
        self.save_position();
        if stamp {
            book.last_played = unix_now();
            log_db(
                self.db.set_last_played(id, book.last_played),
                "update last played",
            );
        }
        self.index = book.current_chapter_index();
        self.book = Some(book);
        true
    }

    /// `continue_book`: the book's current chapter, at its saved position.
    pub(super) fn continue_book(&mut self, id: BookId, play: bool) -> bool {
        if !self.load_book(id, play) {
            return false;
        }
        let index = self.book.as_ref().map_or(0, Book::current_chapter_index);
        self.load_chapter(index, play);
        true
    }

    /// For a chapter that is not the loaded current one.
    pub(super) fn start_chapter(&mut self, book: BookId, chapter: ChapterId) {
        if !self.load_book(book, true) {
            return;
        }
        let Some(loaded) = self.book.as_ref() else {
            return;
        };
        let Some(index) = loaded.chapter_index(chapter) else {
            return;
        };
        if loaded.position != BookPosition::Chapter(chapter) {
            self.reset_chapter(index);
        }
        self.load_chapter(index, true);
    }

    /// Loads the chapter's file if it differs from the loaded one and
    /// seeks to the chapter's saved position when needed.
    pub(super) fn load_chapter(&mut self, index: usize, play: bool) {
        let Some(book) = self.book.as_ref() else {
            return;
        };
        let Some(chapter) = book.chapters.get(index) else {
            return;
        };
        let path = (self.resolve_path)(&self.db, &self.offline_dir, book, chapter);
        let start = navigation::resume_position(chapter);
        let (book_id, chapter_id, speed) = (book.id, chapter.id, book.speed);
        let moved = book.position != BookPosition::Chapter(chapter_id);
        log_db(
            self.db.set_last_played_book(Some(book_id)),
            "save the last played book",
        );
        if !crate::network::exists(&path) {
            return self.file_not_found(chapter_id, path);
        }
        let file_changed = self.loaded.as_ref() != Some(&path);
        self.index = index;
        self.position_engine(path, start, speed, play);
        if file_changed || moved {
            self.set_book_position(BookPosition::Chapter(chapter_id));
            self.pending.push(PlayerEvent::ChapterChanged {
                book: book_id,
                chapter: chapter_id,
            });
        }
    }

    /// Loads `path` (if new) or seeks, then plays when asked.
    fn position_engine(&mut self, path: PathBuf, start: Duration, speed: f32, play: bool) {
        let now = Instant::now();
        if self.loaded.as_ref() != Some(&path) {
            self.host.send(EngineCommand::SetSpeed(speed));
            self.host.send(EngineCommand::Load {
                path: path.clone(),
                start,
                autoplay: play,
            });
            self.loaded = Some(path);
            self.position = start;
            self.filter.expect(start, now);
            self.playing = play;
            return;
        }
        if self.position.abs_diff(start) >= SEEK_THRESHOLD {
            self.host.send(EngineCommand::SetSpeed(speed));
            self.host.send(EngineCommand::Seek(start));
            self.position = start;
            self.filter.expect(start, now);
        }
        if play {
            self.host.send(EngineCommand::Play);
            self.playing = true;
        }
    }

    /// Marks the book finished and unloads it.
    pub(super) fn finish_book(&mut self) {
        let Some(id) = self.book_id() else {
            return;
        };
        self.reset_chapter(self.index);
        self.set_book_position(BookPosition::Finished);
        log_db(
            self.db.set_last_played_book(None),
            "clear the last played book",
        );
        self.unload();
        self.pending.push(PlayerEvent::BookFinished(id));
    }

    /// Stop, unload and let the UI offer "Locate".
    pub(super) fn file_not_found(&mut self, chapter: ChapterId, path: PathBuf) {
        log::warn!("file not found: {}", path.display());
        self.unload();
        self.pending
            .push(PlayerEvent::FileNotFound { chapter, path });
    }

    /// Stops the engine and forgets the book.
    pub(super) fn unload(&mut self) {
        self.host.send(EngineCommand::Stop);
        self.book = None;
        self.index = 0;
        self.loaded = None;
        self.position = Duration::ZERO;
        self.playing = false;
        self.filter.clear();
    }

    /// Re-reads the loaded book, keeping the current chapter and
    /// position; reloads the file only if its playback path changed.
    pub(super) fn reload_current_book(&mut self) {
        if !self.playing {
            self.adopt_newer_progress();
        }
        let (Some(id), Some(chapter_id)) = (self.book_id(), self.chapter_id()) else {
            return;
        };
        self.save_position();
        let fresh = match self.fetch_book(id) {
            Ok(Some(book)) => book,
            Ok(None) => return self.unload(),
            Err(()) => return,
        };
        let index = fresh
            .chapter_index(chapter_id)
            .unwrap_or_else(|| fresh.current_chapter_index());
        self.book = Some(fresh);
        if !self.playback_path_is_loaded(index) {
            self.loaded = None;
        }
        self.load_chapter(index, self.playing);
        if let Some(chapter) = self.chapter_id() {
            self.pending
                .push(PlayerEvent::ChapterChanged { book: id, chapter });
        }
    }

    /// Switches to the stored progress of the paused book when another
    /// device (through the share server) stored newer progress.
    pub(super) fn adopt_newer_progress(&mut self) {
        let Some(id) = self.book_id() else {
            return;
        };
        if let Ok(Some(fresh)) = self.fetch_book(id)
            && self.listened_elsewhere(&fresh)
        {
            self.adopt(fresh);
        }
    }

    /// A paused book whose stored progress is newer than ours came from
    /// another device (network sync); saving our position would undo it.
    fn listened_elsewhere(&self, fresh: &Book) -> bool {
        let ours = self.book.as_ref().map_or(i64::MAX, |b| b.last_played);
        !self.playing && fresh.last_played > ours
    }

    /// Continues the book from the stored progress instead of ours.
    fn adopt(&mut self, fresh: Book) {
        if fresh.position == BookPosition::Finished {
            return self.unload();
        }
        let index = fresh.current_chapter_index();
        self.book = Some(fresh);
        self.loaded = None;
        self.load_chapter(index, false);
    }

    fn playback_path_is_loaded(&self, index: usize) -> bool {
        let (Some(book), Some(loaded)) = (self.book.as_ref(), self.loaded.as_ref()) else {
            return false;
        };
        let Some(chapter) = book.chapters.get(index) else {
            return false;
        };
        (self.resolve_path)(&self.db, &self.offline_dir, book, chapter) == *loaded
    }

    /// Writes the engine position into the current chapter; while playing
    /// it also stamps `last_played`, so it reads "last listened".
    pub(super) fn save_position(&mut self) {
        self.last_save = Instant::now();
        if self.loaded.is_none() {
            return;
        }
        let position = self.position;
        self.set_chapter_position(self.index, position);
        if self.playing {
            self.stamp_last_played();
        }
    }

    fn stamp_last_played(&mut self) {
        let Some(book) = self.book.as_mut() else {
            return;
        };
        book.last_played = unix_now();
        log_db(
            self.db.set_last_played(book.id, book.last_played),
            "update last played",
        );
    }

    /// A chapter's saved position goes back to its start.
    pub(super) fn reset_chapter(&mut self, index: usize) {
        let start = self
            .book
            .as_ref()
            .and_then(|book| book.chapters.get(index))
            .map(|c| c.start);
        if let Some(start) = start {
            self.set_chapter_position(index, start);
        }
    }

    pub(super) fn set_chapter_position(&mut self, index: usize, position: Duration) {
        let Some(chapter) = self
            .book
            .as_mut()
            .and_then(|book| book.chapters.get_mut(index))
        else {
            return;
        };
        chapter.position = position;
        log_db(
            self.db.set_chapter_position(chapter.id, position),
            "save the chapter position",
        );
    }

    pub(super) fn set_book_position(&mut self, position: BookPosition) {
        let Some(book) = self.book.as_mut() else {
            return;
        };
        book.position = position;
        log_db(
            self.db.set_book_position(book.id, position),
            "save the book position",
        );
    }
}
