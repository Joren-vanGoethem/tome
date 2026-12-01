//! The per-frame update: engine events, chapter
//! boundaries, skips and chapter navigation and the sleep
//! timer.

use std::time::{Duration, Instant};

use super::navigation::{self, Jump};
use super::sleep::SleepStep;
use super::{Player, PlayerEvent, PowerAction, SleepTimer};
use crate::audio::{EngineCommand, EngineEvent, EngineState};
use crate::model::{BookPosition, ChapterId};

/// Position persistence interval while playing.
const SAVE_INTERVAL: Duration = Duration::from_secs(1);
/// Longest gap between updates while playing, and while idle.
const PLAYING_POLL: Duration = Duration::from_millis(250);
const IDLE_POLL: Duration = Duration::from_secs(1);

impl Player {
    pub(super) fn update_at(&mut self, now: Instant) -> Vec<PlayerEvent> {
        while let Ok(event) = self.engine_events.try_recv() {
            self.on_engine_event(event, now);
        }
        let elapsed = now.saturating_duration_since(self.last_tick);
        self.last_tick = now;
        self.tick_sleep(elapsed);
        if self.playing && now.saturating_duration_since(self.last_save) >= SAVE_INTERVAL {
            self.save_position();
        }
        self.poll_taps(now);
        self.host.set_inhibit(self.playing);
        std::mem::take(&mut self.pending)
    }

    pub(super) fn next_update_at(&self, now: Instant) -> Duration {
        let poll = if self.playing {
            PLAYING_POLL
        } else {
            IDLE_POLL
        };
        let Some(deadline) = self.taps.deadline() else {
            return poll;
        };
        deadline.saturating_duration_since(now).min(poll)
    }

    fn on_engine_event(&mut self, event: EngineEvent, now: Instant) {
        match event {
            EngineEvent::Position(position) => self.on_position(position, now),
            EngineEvent::Duration(_) => {}
            EngineEvent::StateChanged(state) => {
                self.playing = state == EngineState::Playing && self.loaded.is_some();
            }
            EngineEvent::EndOfStream => self.on_end_of_stream(),
            EngineEvent::Error(message) => self.on_engine_error(message),
        }
    }

    fn on_position(&mut self, position: Duration, now: Instant) {
        if self.loaded.is_none() || !self.filter.accept(position, now) {
            return;
        }
        self.position = position;
        let Some(book) = self.book.as_ref() else {
            return;
        };
        let Some(next) = navigation::advance_in_file(&book.chapters, self.index, position) else {
            return;
        };
        if self.sleep.timer() == SleepTimer::EndOfChapter {
            return self.stop_at_chapter_end(next);
        }
        self.advance_in_file(next);
    }

    /// The next chapter of the same file starts; no reload.
    fn advance_in_file(&mut self, next: usize) {
        let Some(next_id) = self.chapter_id_at(next) else {
            return;
        };
        self.reset_chapter(self.index);
        self.index = next;
        self.save_position();
        self.set_book_position(BookPosition::Chapter(next_id));
        self.chapter_changed();
    }

    /// End-of-chapter sleep mode stops at the chapter end
    /// of multi-chapter files too, ready to resume at the next chapter.
    fn stop_at_chapter_end(&mut self, next: usize) {
        self.pause();
        self.reset_chapter(self.index);
        self.reset_chapter(next);
        self.load_chapter(next, false);
        if let Some(start) = self.chapter().map(|chapter| chapter.start) {
            self.seek_to(start);
        }
        self.sleep_expired();
    }

    /// Next chapter, or finish the book; in end-of-chapter sleep
    /// mode move to the next chapter paused and run the power action.
    /// An end of stream that predates a pending seek or load is stale.
    fn on_end_of_stream(&mut self) {
        self.playing = false;
        if self.book.is_none() || self.filter.is_waiting() {
            return;
        }
        let stop_here = self.sleep.timer() == SleepTimer::EndOfChapter;
        self.go_to_next_chapter(!stop_here);
        if stop_here {
            self.sleep_expired();
        }
    }

    /// A vanished file becomes "File not Found", anything
    /// else a toast; playback stops either way.
    fn on_engine_error(&mut self, message: String) {
        log::warn!("audio engine error: {message}");
        let missing = self
            .loaded
            .clone()
            .filter(|path| !crate::network::exists(path));
        if let (Some(path), Some(chapter)) = (missing, self.chapter_id()) {
            return self.file_not_found(chapter, path);
        }
        self.save_position();
        self.host.send(EngineCommand::Stop);
        self.loaded = None;
        self.playing = false;
        self.filter.clear();
        self.pending.push(PlayerEvent::Error(message));
    }

    // ----- skips and chapter navigation -----

    /// Applies a skip decided by `navigation` as a user action.
    pub(super) fn jump(&mut self, jump: Jump) {
        let before = self.chapter_id();
        match jump {
            Jump::Seek(position) => self.seek_to(position),
            Jump::Chapter { index, position } => {
                self.set_chapter_position(index, position);
                self.load_chapter(index, self.playing);
                self.save_position();
            }
            Jump::Finish => self.finish_book(),
        }
        self.user_changed_chapter(before);
    }

    /// Absolute seek in the loaded file; the position is saved at once.
    pub(super) fn seek_to(&mut self, position: Duration) {
        if self.loaded.is_none() {
            return;
        }
        self.host.send(EngineCommand::Seek(position));
        self.position = position;
        self.filter.expect(position, Instant::now());
        self.save_position();
    }

    /// Next (also end of stream): finish after the last chapter.
    pub(super) fn go_to_next_chapter(&mut self, play: bool) {
        let Some(count) = self.book.as_ref().map(|book| book.chapters.len()) else {
            return;
        };
        self.reset_chapter(self.index);
        let next = self.index + 1;
        if next >= count {
            return self.finish_book();
        }
        self.reset_chapter(next);
        self.load_chapter(next, play);
    }

    /// Previous: first chapter ⇒ restart it paused.
    pub(super) fn go_to_previous_chapter(&mut self) {
        if self.book.is_none() {
            return;
        }
        self.reset_chapter(self.index);
        let Some(previous) = self.index.checked_sub(1) else {
            self.load_chapter(0, false);
            self.pause();
            return;
        };
        self.reset_chapter(previous);
        self.load_chapter(previous, true);
    }

    /// A chapter change by the user cancels the
    /// end-of-chapter timer.
    pub(super) fn user_changed_chapter(&mut self, before: Option<ChapterId>) {
        if self.chapter_id() == before || self.sleep.timer() != SleepTimer::EndOfChapter {
            return;
        }
        let step = self.sleep.finish();
        self.apply_sleep_step(step);
    }

    fn chapter_changed(&mut self) {
        let (Some(book), Some(chapter)) = (self.book_id(), self.chapter_id()) else {
            return;
        };
        self.pending
            .push(PlayerEvent::ChapterChanged { book, chapter });
    }

    fn chapter_id_at(&self, index: usize) -> Option<ChapterId> {
        Some(self.book.as_ref()?.chapters.get(index)?.id)
    }

    // ----- sleep timer -----

    fn tick_sleep(&mut self, elapsed: Duration) {
        if self.book.is_none() {
            return;
        }
        let left = self.chapter_wall_left();
        let step = self.sleep.tick(elapsed, self.playing, left);
        self.apply_sleep_step(step);
    }

    /// Wall time left in the current chapter at the current speed.
    pub(super) fn chapter_wall_left(&self) -> Duration {
        let Some(chapter) = self.chapter() else {
            return Duration::ZERO;
        };
        navigation::wall_time_left(chapter, self.position, self.speed())
    }

    pub(super) fn apply_sleep_step(&mut self, step: SleepStep) {
        match step {
            SleepStep::Idle => {}
            SleepStep::Gain(_) => self.send_volume(),
            SleepStep::Expired => self.sleep_expired(),
        }
    }

    /// Pause, restore the volume and run the power action.
    fn sleep_expired(&mut self) {
        self.pause();
        self.sleep.finish();
        self.send_volume();
        self.host.power(self.power);
        let quit = self.power == PowerAction::Shutdown;
        self.pending.push(PlayerEvent::SleepTimerFinished { quit });
    }
}
