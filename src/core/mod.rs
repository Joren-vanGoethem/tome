//! Playback core: owns the audio engine, the loaded book,
//! position persistence, chapter navigation, the sleep timer and the sleep
//! inhibitor. It lives on the UI thread; call [`Player::update`] every frame.
//!
//! CONTRACT: the public signatures below are fixed; the UI is written
//! against them. The logic lives in the submodules:
//! - `navigation`: pure skip/boundary decisions,
//! - `sleep`: the sleep-timer state machine,
//! - `taps`: the MPRIS double-tap rule,
//! - `tracking`: filtering stale engine positions,
//! - `loading`: loading books/chapters and persistence,
//! - `playback`: engine events, the per-frame update and skips,
//! - `remote`: MPRIS/CLI commands,
//! - `host`: engine, inhibitor and power action behind a trait.

mod host;
mod loading;
mod navigation;
mod playback;
mod remote;
mod sleep;
mod taps;
mod tracking;

#[cfg(test)]
mod tests;

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::{Duration, Instant};

use crossbeam_channel::Receiver;

use crate::audio::{EngineCommand, EngineEvent, snap_speed};
use crate::db::Database;
use crate::model::{Book, BookId, Chapter, ChapterId};
use crate::offline;
use crate::remote::{NowPlaying, PlaybackStatus, RemoteCommand};

use host::{Host, SystemHost};
use navigation::Jump;
use sleep::SleepClock;
use taps::DoubleTap;
use tracking::PositionFilter;

/// Fade-out length before the sleep timer pauses.
pub const FADEOUT: Duration = Duration::from_secs(20);

/// Something the UI must react to.
#[derive(Debug, Clone, PartialEq)]
pub enum PlayerEvent {
    /// A different book or chapter is loaded; refresh views.
    ChapterChanged { book: BookId, chapter: ChapterId },
    /// The last chapter ended; the book is unloaded.
    BookFinished(BookId),
    /// Show the "File not Found" dialog with a Locate action.
    FileNotFound { chapter: ChapterId, path: PathBuf },
    /// Show a toast.
    Error(String),
    /// The sleep timer ran out and playback paused; the power action (if
    /// any) has been requested. `quit` is true for Shutdown: the UI closes.
    SleepTimerFinished { quit: bool },
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub enum SleepTimer {
    #[default]
    Off,
    /// Wall-clock time left; only counts down while playing.
    Remaining(Duration),
    /// Stop when the current chapter ends, including chapters inside multi-chapter files).
    EndOfChapter,
}

/// What happens after the sleep timer stops playback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PowerAction {
    #[default]
    None,
    Suspend,
    Shutdown,
}

/// Skip amounts and the replay flag, copied from the settings.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SkipConfig {
    pub rewind: Duration,
    pub forward: Duration,
}

/// Picks the file to play for a chapter; a field so tests can
/// bypass the offline cache.
type PathResolver = fn(&Database, &Path, &Book, &Chapter) -> PathBuf;

pub struct Player {
    db: Rc<Database>,
    resolve_path: PathResolver,
    offline_dir: PathBuf,
    host: Box<dyn Host>,
    engine_events: Receiver<EngineEvent>,
    book: Option<Book>,
    /// Index of the current chapter in `book.chapters`.
    index: usize,
    /// File currently loaded in the engine; `None` after a stop or error.
    loaded: Option<PathBuf>,
    /// Engine position, absolute inside the loaded file.
    position: Duration,
    playing: bool,
    /// User volume; the sleep fade multiplies it.
    volume: f32,
    sleep: SleepClock,
    power: PowerAction,
    taps: DoubleTap,
    /// Skip amounts of the latest MPRIS tap, for the delayed single tap.
    tap_skip: Option<SkipConfig>,
    filter: PositionFilter,
    last_tick: Instant,
    last_save: Instant,
    pending: Vec<PlayerEvent>,
}

impl Player {
    /// Spawns the audio engine. `offline_dir` is where the offline cache
    /// keeps copies.
    pub fn new(db: Rc<Database>, volume: f32, offline_dir: PathBuf) -> Self {
        let (host, events) = SystemHost::spawn();
        Self::with_host(db, volume, offline_dir, Box::new(host), events)
    }

    fn with_host(
        db: Rc<Database>,
        volume: f32,
        offline_dir: PathBuf,
        host: Box<dyn Host>,
        engine_events: Receiver<EngineEvent>,
    ) -> Self {
        let now = Instant::now();
        let mut player = Self {
            db,
            resolve_path: offline::playback_path,
            offline_dir,
            host,
            engine_events,
            book: None,
            index: 0,
            loaded: None,
            position: Duration::ZERO,
            playing: false,
            volume: 1.0,
            sleep: SleepClock::default(),
            power: PowerAction::None,
            taps: DoubleTap::default(),
            tap_skip: None,
            filter: PositionFilter::default(),
            last_tick: now,
            last_save: now,
            pending: Vec::new(),
        };
        player.set_volume(volume);
        player
    }

    /// Loads the last played book paused; rewinds once by
    /// `skip.rewind × speed` when `replay` is set.
    pub fn restore_last_played(&mut self, replay: bool, skip: SkipConfig) {
        let id = match self.db.last_played_book() {
            Ok(Some(id)) => id,
            Ok(None) => return,
            Err(error) => return log::error!("cannot read the last played book: {error:#}"),
        };
        if !self.continue_book(id, false) {
            return;
        }
        if replay {
            self.rewind(skip);
        }
        self.save_position();
    }

    /// Drains engine events, saves the position once per second while
    /// playing, advances chapters at their end, runs the sleep
    /// timer and MPRIS double-tap timers. Returns events for the UI.
    pub fn update(&mut self) -> Vec<PlayerEvent> {
        self.update_at(Instant::now())
    }

    /// How soon `update` needs to run again (for `request_repaint_after`).
    pub fn next_update_in(&self) -> Duration {
        self.next_update_at(Instant::now())
    }

    // ----- state -----

    pub fn book(&self) -> Option<&Book> {
        self.book.as_ref()
    }

    pub fn chapter(&self) -> Option<&Chapter> {
        self.book.as_ref()?.chapters.get(self.index)
    }

    pub fn is_playing(&self) -> bool {
        self.playing
    }

    /// Media position inside the current chapter.
    pub fn position_in_chapter(&self) -> Duration {
        let Some(chapter) = self.chapter() else {
            return Duration::ZERO;
        };
        let relative = self.position.saturating_sub(chapter.start);
        if chapter.length.is_zero() {
            return relative;
        }
        relative.min(chapter.length)
    }

    pub fn speed(&self) -> f32 {
        self.book.as_ref().map_or(1.0, |book| book.speed)
    }

    pub fn volume(&self) -> f32 {
        self.volume
    }

    /// Snapshot for MPRIS (cover_path is left for the UI to fill in).
    /// Author and reader are the raw columns; the UI applies the swap.
    pub fn now_playing(&self) -> NowPlaying {
        let mut snapshot = NowPlaying {
            status: self.status(),
            volume: f64::from(self.volume),
            rate: f64::from(self.speed()),
            ..NowPlaying::default()
        };
        let (Some(book), Some(chapter)) = (self.book.as_ref(), self.chapter()) else {
            return snapshot;
        };
        snapshot.chapter_id = Some(chapter.id);
        snapshot.book_title = book.name.clone();
        snapshot.chapter_title = chapter.display_name();
        snapshot.author = book.author.clone();
        snapshot.reader = book.reader.clone();
        snapshot.chapter_number = (self.index + 1) as u32;
        snapshot.position = self.position_in_chapter();
        snapshot.length = chapter.length;
        snapshot.can_go_next = true;
        snapshot.can_go_previous = true;
        snapshot
    }

    fn status(&self) -> PlaybackStatus {
        if self.book.is_none() {
            return PlaybackStatus::Stopped;
        }
        if self.playing {
            return PlaybackStatus::Playing;
        }
        PlaybackStatus::Paused
    }

    // ----- commands -----

    /// Toggles if `book` is loaded, otherwise continues it and plays.
    pub fn play_pause_book(&mut self, book: BookId) {
        if self.book_id() == Some(book) {
            return self.toggle();
        }
        let before = self.chapter_id();
        self.continue_book(book, true);
        self.user_changed_chapter(before);
    }

    pub fn play_chapter(&mut self, book: BookId, chapter: ChapterId) {
        if self.book_id() == Some(book) && self.chapter_id() == Some(chapter) {
            return self.toggle();
        }
        let before = self.chapter_id();
        self.start_chapter(book, chapter);
        self.user_changed_chapter(before);
    }

    pub fn play(&mut self) {
        if self.book.is_none() {
            return;
        }
        // Another device may have listened on since we paused.
        self.adopt_newer_progress();
        if self.loaded.is_none() {
            return self.load_chapter(self.index, true);
        }
        self.host.send(EngineCommand::Play);
        self.playing = true;
    }

    pub fn pause(&mut self) {
        if self.loaded.is_none() {
            return;
        }
        self.save_position();
        self.host.send(EngineCommand::Pause);
        self.playing = false;
    }

    pub fn toggle(&mut self) {
        if self.playing {
            return self.pause();
        }
        self.play();
    }

    /// Stops and unloads the book (MPRIS Stop).
    pub fn stop(&mut self) {
        if self.book.is_none() {
            return;
        }
        self.save_position();
        self.unload();
    }

    pub fn rewind(&mut self, skip: SkipConfig) {
        let amount = skip.rewind.mul_f32(self.speed());
        self.skip_with(|chapters, index, position| {
            navigation::rewind(chapters, index, position, amount)
        });
    }

    /// With the intended carry-over.
    pub fn forward(&mut self, skip: SkipConfig) {
        let amount = skip.forward.mul_f32(self.speed());
        self.skip_with(|chapters, index, position| {
            navigation::forward(chapters, index, position, amount)
        });
    }

    pub fn next_chapter(&mut self) {
        let before = self.chapter_id();
        self.go_to_next_chapter(true);
        self.user_changed_chapter(before);
    }

    /// Always the previous chapter; on the first one restart it paused.
    pub fn previous_chapter(&mut self) {
        let before = self.chapter_id();
        self.go_to_previous_chapter();
        self.user_changed_chapter(before);
    }

    /// Seek bar: position relative to the current chapter start.
    pub fn seek_in_chapter(&mut self, position: Duration) {
        let Some(chapter) = self.chapter() else {
            return;
        };
        let offset = if chapter.length.is_zero() {
            position
        } else {
            position.min(chapter.length)
        };
        let target = chapter.start + offset;
        self.seek_to(target);
    }

    /// Clamped to 0.5..=3.5 and saved per book.
    pub fn set_speed(&mut self, speed: f32) {
        if !speed.is_finite() {
            return;
        }
        let Some(book) = self.book.as_mut() else {
            return;
        };
        let speed = snap_speed(speed);
        book.speed = speed;
        loading::log_db(
            self.db.set_book_speed(book.id, speed),
            "save the playback speed",
        );
        self.host.send(EngineCommand::SetSpeed(speed));
    }

    /// Clamped to 0..=1. The caller persists it in the settings.
    pub fn set_volume(&mut self, volume: f32) {
        if !volume.is_finite() {
            return;
        }
        self.volume = volume.clamp(0.0, 1.0);
        self.send_volume();
    }

    /// Executes an MPRIS/CLI command. `Raise` and `Quit` are the UI's job
    /// and are ignored here. Next/Previous use the double-tap rule
    /// (400 ms window): one tap forwards/rewinds, two taps skip a chapter.
    pub fn handle_remote(&mut self, command: RemoteCommand, skip: SkipConfig) {
        self.handle_remote_at(command, skip, Instant::now());
    }

    /// Re-reads the loaded book from the database after a scan or a library
    /// change, keeping playback state. Unloads it if it is gone.
    pub fn reload_book(&mut self) {
        self.reload_current_book();
    }

    /// Unloads the book if it is the given one (book removed/marked).
    pub fn unload_book(&mut self, book: BookId) {
        if self.book_id() == Some(book) {
            self.stop();
        }
    }

    // ----- sleep timer -----

    pub fn sleep_timer(&self) -> SleepTimer {
        self.sleep.timer()
    }

    pub fn set_sleep_timer(&mut self, timer: SleepTimer) {
        let step = self.sleep.set(timer);
        self.apply_sleep_step(step);
    }

    /// "+ 5 minutes".
    pub fn extend_sleep_timer(&mut self, by: Duration) {
        let left = self.chapter_wall_left();
        let step = self.sleep.extend(by, left);
        self.apply_sleep_step(step);
    }

    pub fn power_action(&self) -> PowerAction {
        self.power
    }

    pub fn set_power_action(&mut self, action: PowerAction) {
        self.power = action;
    }

    // ----- small private helpers shared by the submodules -----

    fn book_id(&self) -> Option<BookId> {
        self.book.as_ref().map(|book| book.id)
    }

    fn chapter_id(&self) -> Option<ChapterId> {
        self.chapter().map(|chapter| chapter.id)
    }

    fn send_volume(&self) {
        let gain = self.sleep.gain();
        self.host.send(EngineCommand::SetVolume(self.volume * gain));
    }

    /// Computes a skip on the loaded book and applies it as a user action.
    fn skip_with(&mut self, decide: impl FnOnce(&[Chapter], usize, Duration) -> Jump) {
        if self.loaded.is_none() {
            return;
        }
        let Some(book) = self.book.as_ref() else {
            return;
        };
        let jump = decide(&book.chapters, self.index, self.position);
        self.jump(jump);
    }
}
