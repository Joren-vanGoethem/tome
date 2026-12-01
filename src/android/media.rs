//! Android's stand-in for MPRIS: the playback notification and media
//! session in `PlaybackService` (Java). It shows the shared [`NowPlaying`]
//! snapshot and turns its buttons, headset keys and Bluetooth controls into
//! [`RemoteCommand`]s on the same link MPRIS uses on the desktop.

use std::cell::{Cell, RefCell};
use std::sync::Mutex;

use crate::remote::{NowPlaying, PlaybackStatus, RemoteCommand, RemoteLink};

use super::bridge;

/// Skip length of the notification's rewind and forward buttons.
const SKIP_MICROS: i64 = 30_000_000;

static REMOTE: Mutex<Option<RemoteLink>> = Mutex::new(None);

/// What the notification shows; a change is pushed to Java.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Shown {
    status: PlaybackStatus,
    /// Book title.
    pub title: String,
    /// Chapter title.
    pub text: String,
    /// Cover image file, or empty.
    pub cover: String,
}

impl Shown {
    fn of(now: &NowPlaying) -> Self {
        Self {
            status: now.status,
            title: now.book_title.clone(),
            text: now.chapter_title.clone(),
            cover: now
                .cover_path
                .as_ref()
                .map(|path| path.display().to_string())
                .unwrap_or_default(),
        }
    }
}

/// Mirrors the snapshot into the notification; dropping it removes it.
pub struct MprisHandle {
    link: RemoteLink,
    shown: RefCell<Option<Shown>>,
    /// The service runs from the first play until playback stops, so a
    /// merely restored book shows no notification.
    started: Cell<bool>,
}

impl MprisHandle {
    /// Pushes the snapshot to the notification when it changed. Cheap
    /// otherwise, so it may run every frame.
    pub fn refresh(&self) {
        let shown = Shown::of(&self.link.snapshot());
        if self.shown.borrow().as_ref() == Some(&shown) {
            return;
        }
        let playing = shown.status == PlaybackStatus::Playing;
        let started = match shown.status {
            PlaybackStatus::Playing => true,
            PlaybackStatus::Paused => self.started.get(),
            PlaybackStatus::Stopped => false,
        };
        self.started.set(started);
        bridge::update_session(started, playing, &shown);
        *self.shown.borrow_mut() = Some(shown);
    }
}

impl Drop for MprisHandle {
    fn drop(&mut self) {
        bridge::stop_session();
    }
}

/// Connects the notification's controls to `link`.
pub fn spawn(link: RemoteLink) -> anyhow::Result<MprisHandle> {
    if let Ok(mut slot) = REMOTE.lock() {
        *slot = Some(link.clone());
    }
    Ok(MprisHandle {
        link,
        shown: RefCell::new(None),
        started: Cell::new(false),
    })
}

/// Maps a `PlaybackService.CMD_*` code to the remote command it stands for.
fn command(code: i32) -> Option<RemoteCommand> {
    Some(match code {
        0 => RemoteCommand::PlayPause,
        1 => RemoteCommand::Play,
        2 => RemoteCommand::Pause,
        3 => RemoteCommand::Next,
        4 => RemoteCommand::Previous,
        5 => RemoteCommand::SeekBy(-SKIP_MICROS),
        6 => RemoteCommand::SeekBy(SKIP_MICROS),
        7 => RemoteCommand::Stop,
        _ => return None,
    })
}

/// Called from Java (any thread) when a media control is used.
pub fn on_command(code: i32) {
    let Some(command) = command(code) else {
        log::warn!("unknown media command {code}");
        return;
    };
    let link = REMOTE.lock().ok().and_then(|slot| slot.clone());
    if let Some(link) = link {
        link.send(command);
    }
}
