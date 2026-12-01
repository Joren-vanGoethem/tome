//! Sleep-timer state machine, free of audio and time sources:
//! the player feeds it elapsed wall time and the chapter's remaining time.

use std::time::Duration;

use super::{FADEOUT, SleepTimer};

/// Volume changes smaller than this are not sent to the engine (the engine
/// output ramps between values anyway).
const GAIN_STEP: f32 = 0.005;

/// What the player must do after a tick.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum SleepStep {
    /// Nothing changed.
    Idle,
    /// Apply this fade gain (multiplies the user volume).
    Gain(f32),
    /// The countdown reached zero: pause and run the power action.
    Expired,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SleepClock {
    timer: SleepTimer,
    /// Gain currently applied to the engine volume.
    gain: f32,
}

impl Default for SleepClock {
    fn default() -> Self {
        Self {
            timer: SleepTimer::Off,
            gain: 1.0,
        }
    }
}

impl SleepClock {
    pub(crate) fn timer(&self) -> SleepTimer {
        self.timer
    }

    pub(crate) fn gain(&self) -> f32 {
        self.gain
    }

    /// Replaces the timer; a new timer starts unfaded (intended reset).
    pub(crate) fn set(&mut self, timer: SleepTimer) -> SleepStep {
        self.timer = match timer {
            SleepTimer::Remaining(left) if left.is_zero() => SleepTimer::Off,
            other => other,
        };
        self.apply_gain(1.0)
    }

    /// "+ 5 minutes"; `chapter_left` is the wall time left in the chapter.
    pub(crate) fn extend(&mut self, by: Duration, chapter_left: Duration) -> SleepStep {
        let left = match self.timer {
            SleepTimer::Off => Duration::ZERO,
            SleepTimer::Remaining(left) => left,
            SleepTimer::EndOfChapter => chapter_left,
        };
        self.set(SleepTimer::Remaining(left + by))
    }

    /// Advances the countdown by `elapsed` wall time (only while playing,
    /// ) and computes the fade gain. End-of-chapter mode fades over the
    /// chapter's last seconds; the player stops it at the chapter end.
    pub(crate) fn tick(
        &mut self,
        elapsed: Duration,
        playing: bool,
        chapter_left: Duration,
    ) -> SleepStep {
        let left = match self.timer {
            SleepTimer::Off => return SleepStep::Idle,
            SleepTimer::EndOfChapter => return self.apply_gain(fade_gain(chapter_left)),
            SleepTimer::Remaining(left) if playing => left.saturating_sub(elapsed),
            SleepTimer::Remaining(left) => left,
        };
        if left.is_zero() {
            self.timer = SleepTimer::Off;
            self.gain = 1.0;
            return SleepStep::Expired;
        }
        self.timer = SleepTimer::Remaining(left);
        self.apply_gain(fade_gain(left))
    }

    /// The timer fired at a chapter end or was cancelled; full volume again.
    pub(crate) fn finish(&mut self) -> SleepStep {
        self.set(SleepTimer::Off)
    }

    fn apply_gain(&mut self, gain: f32) -> SleepStep {
        let restoring = gain >= 1.0 && self.gain < 1.0;
        if (gain - self.gain).abs() < GAIN_STEP && !restoring {
            return SleepStep::Idle;
        }
        self.gain = gain;
        SleepStep::Gain(gain)
    }
}

/// Linear fade over the last [`FADEOUT`] of the timer.
pub(crate) fn fade_gain(left: Duration) -> f32 {
    (left.as_secs_f32() / FADEOUT.as_secs_f32()).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEC: Duration = Duration::from_secs(1);

    fn remaining(clock: &SleepClock) -> Duration {
        match clock.timer() {
            SleepTimer::Remaining(left) => left,
            other => panic!("unexpected timer {other:?}"),
        }
    }

    #[test]
    fn counts_down_only_while_playing() {
        let mut clock = SleepClock::default();
        clock.set(SleepTimer::Remaining(60 * SEC));
        clock.tick(10 * SEC, false, SEC);
        assert_eq!(remaining(&clock), 60 * SEC);
        clock.tick(10 * SEC, true, SEC);
        assert_eq!(remaining(&clock), 50 * SEC);
    }

    #[test]
    fn fades_linearly_then_expires() {
        let mut clock = SleepClock::default();
        clock.set(SleepTimer::Remaining(30 * SEC));
        assert_eq!(clock.tick(10 * SEC, true, SEC), SleepStep::Idle);
        assert_eq!(clock.tick(10 * SEC, true, SEC), SleepStep::Gain(0.5));
        assert_eq!(clock.tick(10 * SEC, true, SEC), SleepStep::Expired);
        assert_eq!(clock.timer(), SleepTimer::Off);
        assert_eq!(clock.gain(), 1.0);
    }

    #[test]
    fn a_new_timer_restores_full_volume() {
        let mut clock = SleepClock::default();
        clock.set(SleepTimer::Remaining(10 * SEC));
        assert_eq!(clock.tick(SEC, true, SEC), SleepStep::Gain(0.45));
        assert_eq!(
            clock.set(SleepTimer::Remaining(60 * SEC)),
            SleepStep::Gain(1.0)
        );
        assert_eq!(clock.set(SleepTimer::Off), SleepStep::Idle);
    }

    #[test]
    fn end_of_chapter_fades_but_never_expires_by_itself() {
        let mut clock = SleepClock::default();
        clock.set(SleepTimer::EndOfChapter);
        assert_eq!(clock.tick(SEC, true, 100 * SEC), SleepStep::Idle);
        assert_eq!(clock.tick(SEC, true, 5 * SEC), SleepStep::Gain(0.25));
        assert_eq!(clock.tick(SEC, true, Duration::ZERO), SleepStep::Gain(0.0));
        assert_eq!(clock.timer(), SleepTimer::EndOfChapter);
        assert_eq!(clock.finish(), SleepStep::Gain(1.0));
    }

    #[test]
    fn extend_adds_to_the_remaining_time() {
        let mut clock = SleepClock::default();
        clock.set(SleepTimer::Remaining(10 * SEC));
        clock.extend(300 * SEC, SEC);
        assert_eq!(remaining(&clock), 310 * SEC);
    }

    #[test]
    fn extend_in_chapter_mode_starts_from_the_chapter_end() {
        let mut clock = SleepClock::default();
        clock.set(SleepTimer::EndOfChapter);
        clock.extend(300 * SEC, 42 * SEC);
        assert_eq!(remaining(&clock), 342 * SEC);
    }
}
