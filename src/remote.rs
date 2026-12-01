//! Contract between the playback core and remote front-ends (MPRIS, CLI).
//!
//! Remote front-ends never touch the core directly: they read a shared
//! [`NowPlaying`] snapshot and send [`RemoteCommand`]s through a channel.
//! The core drains the channel on the UI thread and refreshes the snapshot.

use std::path::PathBuf;
use std::sync::{Arc, RwLock};
use std::time::Duration;

/// A command a remote front-end asks the playback core to execute.
#[derive(Debug, Clone, PartialEq)]
pub enum RemoteCommand {
    Play,
    Pause,
    PlayPause,
    Stop,
    /// Next chapter.
    Next,
    /// Previous chapter (or restart of the current one, see the core rules).
    Previous,
    /// Relative seek in MICROSECONDS (the MPRIS unit); negative values rewind.
    SeekBy(i64),
    /// Absolute position inside the current chapter, as MPRIS defines it.
    SetPosition {
        chapter_id: i64,
        position: Duration,
    },
    SetVolume(f64),
    SetRate(f64),
    /// Bring the main window to the front.
    Raise,
    Quit,
}

/// The playback state as MPRIS names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlaybackStatus {
    Playing,
    Paused,
    #[default]
    Stopped,
}

impl PlaybackStatus {
    pub fn as_mpris(self) -> &'static str {
        match self {
            PlaybackStatus::Playing => "Playing",
            PlaybackStatus::Paused => "Paused",
            PlaybackStatus::Stopped => "Stopped",
        }
    }
}

/// A read-only snapshot of what is playing, refreshed by the core.
#[derive(Debug, Clone, Default)]
pub struct NowPlaying {
    pub status: PlaybackStatus,
    /// Database id of the current chapter; MPRIS track ids derive from it.
    pub chapter_id: Option<i64>,
    pub book_title: String,
    pub chapter_title: String,
    pub author: String,
    pub reader: String,
    /// 1-based position of the chapter in the book.
    pub chapter_number: u32,
    pub cover_path: Option<PathBuf>,
    /// Position inside the current chapter.
    pub position: Duration,
    /// Length of the current chapter.
    pub length: Duration,
    pub volume: f64,
    pub rate: f64,
    pub can_go_next: bool,
    pub can_go_previous: bool,
}

pub type SharedNowPlaying = Arc<RwLock<NowPlaying>>;

/// Wakes the UI thread so it drains the command channel promptly.
pub type Waker = Arc<dyn Fn() + Send + Sync>;

/// Sending half handed to remote front-ends.
#[derive(Clone)]
pub struct RemoteLink {
    pub commands: crossbeam_channel::Sender<RemoteCommand>,
    pub now_playing: SharedNowPlaying,
    pub waker: Waker,
}

impl RemoteLink {
    /// Sends a command and wakes the UI thread. A closed channel means the
    /// app is shutting down, so the command is dropped on purpose.
    pub fn send(&self, command: RemoteCommand) {
        if self.commands.send(command).is_ok() {
            (self.waker)();
        }
    }

    pub fn snapshot(&self) -> NowPlaying {
        self.now_playing
            .read()
            .map(|guard| guard.clone())
            .unwrap_or_default()
    }
}
