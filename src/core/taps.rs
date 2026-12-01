//! MPRIS Next/Previous double-tap rule: one tap skips forward or
//! back after a short delay, a second tap within the window skips a chapter.

use std::time::{Duration, Instant};

/// GTK's default double-click time.
pub(crate) const DOUBLE_TAP_WINDOW: Duration = Duration::from_millis(400);
/// A single tap fires this long after it was pressed (`t + 10 ms`).
pub(crate) const SINGLE_TAP_DELAY: Duration = Duration::from_millis(410);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Direction {
    Next,
    Previous,
}

/// What a tap or an expired delay asks the player to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TapAction {
    /// Forward (Next) or rewind (Previous) by the skip amount.
    Skip(Direction),
    /// Next or previous chapter.
    Chapter(Direction),
}

#[derive(Debug, Clone, Copy)]
struct Pending {
    direction: Direction,
    pressed: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct DoubleTap {
    pending: Option<Pending>,
}

impl DoubleTap {
    /// Registers a press. A second press of the same direction inside the
    /// window becomes a chapter skip; a press of the other direction fires
    /// the waiting skip at once and starts a new wait.
    pub(crate) fn tap(&mut self, direction: Direction, now: Instant) -> Option<TapAction> {
        let previous = self.pending.replace(Pending {
            direction,
            pressed: now,
        });
        let previous = previous?;
        if previous.direction != direction {
            return Some(TapAction::Skip(previous.direction));
        }
        if now.saturating_duration_since(previous.pressed) > DOUBLE_TAP_WINDOW {
            return Some(TapAction::Skip(direction));
        }
        self.pending = None;
        Some(TapAction::Chapter(direction))
    }

    /// The single-tap skip once its delay has passed.
    pub(crate) fn poll(&mut self, now: Instant) -> Option<TapAction> {
        let due = self.deadline()?;
        if now < due {
            return None;
        }
        let pending = self.pending.take()?;
        Some(TapAction::Skip(pending.direction))
    }

    pub(crate) fn deadline(&self) -> Option<Instant> {
        self.pending.map(|p| p.pressed + SINGLE_TAP_DELAY)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ms(n: u64) -> Duration {
        Duration::from_millis(n)
    }

    #[test]
    fn single_tap_skips_after_the_delay() {
        let start = Instant::now();
        let mut taps = DoubleTap::default();
        assert_eq!(taps.tap(Direction::Next, start), None);
        assert_eq!(taps.poll(start + ms(409)), None);
        assert_eq!(
            taps.poll(start + ms(410)),
            Some(TapAction::Skip(Direction::Next))
        );
        assert_eq!(taps.poll(start + ms(900)), None);
        assert_eq!(taps.deadline(), None);
    }

    #[test]
    fn double_tap_skips_a_chapter_and_cancels_the_skip() {
        let start = Instant::now();
        let mut taps = DoubleTap::default();
        taps.tap(Direction::Previous, start);
        let action = taps.tap(Direction::Previous, start + ms(300));
        assert_eq!(action, Some(TapAction::Chapter(Direction::Previous)));
        assert_eq!(taps.poll(start + ms(2000)), None);
    }

    #[test]
    fn other_direction_fires_the_waiting_skip() {
        let start = Instant::now();
        let mut taps = DoubleTap::default();
        taps.tap(Direction::Next, start);
        let action = taps.tap(Direction::Previous, start + ms(100));
        assert_eq!(action, Some(TapAction::Skip(Direction::Next)));
        assert_eq!(
            taps.poll(start + ms(510)),
            Some(TapAction::Skip(Direction::Previous))
        );
    }

    #[test]
    fn late_second_tap_is_not_a_double_tap() {
        let start = Instant::now();
        let mut taps = DoubleTap::default();
        taps.tap(Direction::Next, start);
        let action = taps.tap(Direction::Next, start + ms(405));
        assert_eq!(action, Some(TapAction::Skip(Direction::Next)));
        assert_eq!(taps.deadline(), Some(start + ms(815)));
    }
}
