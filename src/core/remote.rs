//! MPRIS/CLI commands.
//!
//! `Play` deliberately follows the MPRIS specification (start playback)
//! instead of toggling; `PlayPause` is the toggle.

use std::time::{Duration, Instant};

use super::taps::{Direction, TapAction};
use super::{Player, SkipConfig, navigation};
use crate::model::ChapterId;
use crate::remote::RemoteCommand;

impl Player {
    pub(super) fn handle_remote_at(
        &mut self,
        command: RemoteCommand,
        skip: SkipConfig,
        now: Instant,
    ) {
        match command {
            RemoteCommand::Play => self.play(),
            RemoteCommand::Pause => self.pause(),
            RemoteCommand::PlayPause => self.toggle(),
            RemoteCommand::Stop => self.stop(),
            RemoteCommand::Next => self.tap(Direction::Next, skip, now),
            RemoteCommand::Previous => self.tap(Direction::Previous, skip, now),
            RemoteCommand::SeekBy(micros) => self.seek_by_micros(micros),
            RemoteCommand::SetPosition {
                chapter_id,
                position,
            } => self.set_position(chapter_id, position),
            RemoteCommand::SetVolume(volume) => self.set_volume(volume as f32),
            RemoteCommand::SetRate(rate) => self.set_speed(rate as f32),
            RemoteCommand::Raise | RemoteCommand::Quit => {}
        }
    }

    /// Fires the delayed single tap once its deadline passed.
    pub(super) fn poll_taps(&mut self, now: Instant) {
        let Some(action) = self.taps.poll(now) else {
            return;
        };
        self.run_tap(action);
    }

    fn tap(&mut self, direction: Direction, skip: SkipConfig, now: Instant) {
        let action = self.taps.tap(direction, now);
        if let Some(action) = action {
            self.run_tap(action);
        }
        self.tap_skip = Some(skip);
    }

    fn run_tap(&mut self, action: TapAction) {
        let Some(skip) = self.tap_skip else {
            return;
        };
        match action {
            TapAction::Skip(Direction::Next) => self.forward(skip),
            TapAction::Skip(Direction::Previous) => self.rewind(skip),
            TapAction::Chapter(Direction::Next) => self.next_chapter(),
            TapAction::Chapter(Direction::Previous) => self.previous_chapter(),
        }
    }

    /// MPRIS `Seek`: relative within the book, crossing chapters like
    /// rewind/forward (media time, not scaled by speed).
    fn seek_by_micros(&mut self, micros: i64) {
        self.skip_with(|chapters, index, position| {
            navigation::seek_by(chapters, index, position, micros)
        });
    }

    /// MPRIS `SetPosition`: chapter-relative; stale track ids are ignored.
    fn set_position(&mut self, chapter_id: ChapterId, position: Duration) {
        if self.chapter_id() != Some(chapter_id) {
            return;
        }
        self.seek_in_chapter(position);
    }
}
