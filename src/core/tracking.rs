//! Drops engine position reports that predate the latest seek or load.
//!
//! The engine reports positions asynchronously; reports already queued when
//! a seek is sent still describe the old position. Acting on them would save
//! a wrong position or trigger a false chapter advance. After a seek the
//! engine reports the new position at once, so reports are ignored until one
//! lands near the target (or a safety timeout passes).

use std::time::{Duration, Instant};

/// How far the engine's reported seek result may differ from the request.
const SEEK_TOLERANCE: Duration = Duration::from_millis(1500);
/// Give up waiting for the seek report after this long.
const SEEK_TIMEOUT: Duration = Duration::from_secs(1);

#[derive(Debug, Clone, Copy)]
struct Expected {
    target: Duration,
    since: Instant,
}

#[derive(Debug, Default)]
pub(crate) struct PositionFilter {
    expected: Option<Expected>,
}

impl PositionFilter {
    /// A seek or load to `target` was sent.
    pub(crate) fn expect(&mut self, target: Duration, now: Instant) {
        self.expected = Some(Expected { target, since: now });
    }

    /// Stop waiting (the engine reported an error or was stopped).
    pub(crate) fn clear(&mut self) {
        self.expected = None;
    }

    /// A seek or load was sent and its position report has not arrived.
    pub(crate) fn is_waiting(&self) -> bool {
        self.expected.is_some()
    }

    /// Whether a reported position should be trusted.
    pub(crate) fn accept(&mut self, position: Duration, now: Instant) -> bool {
        let Some(expected) = self.expected else {
            return true;
        };
        let settled = position.abs_diff(expected.target) <= SEEK_TOLERANCE
            || now.saturating_duration_since(expected.since) >= SEEK_TIMEOUT;
        if settled {
            self.expected = None;
        }
        settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secs(n: u64) -> Duration {
        Duration::from_secs(n)
    }

    #[test]
    fn ignores_reports_until_the_seek_lands() {
        let now = Instant::now();
        let mut filter = PositionFilter::default();
        assert!(filter.accept(secs(5), now));
        filter.expect(secs(100), now);
        assert!(!filter.accept(secs(6), now));
        assert!(filter.accept(secs(100), now));
        assert!(filter.accept(secs(7), now));
    }

    #[test]
    fn times_out_when_the_seek_report_never_comes() {
        let now = Instant::now();
        let mut filter = PositionFilter::default();
        filter.expect(secs(100), now);
        assert!(filter.accept(secs(6), now + SEEK_TIMEOUT));
    }
}
