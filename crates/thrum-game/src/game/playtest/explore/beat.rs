//! One thread publishes the tick it is playing. The watchdog reads it without stopping that thread.

use std::{
    sync::atomic::{AtomicBool, AtomicU64, Ordering},
    time::{Duration, Instant},
};
use thrum_playtest::explore::Moment;

/// The number of an attempt that is no part of the search, such as a way that is played again.
pub(super) const NO_ATTEMPT: u64 = u64::MAX;

/// Where one of the game's threads is, for whoever watches that a tick comes to an end.
pub(super) struct Beat {
    /// The attempt and its tick, and when that tick began in milliseconds, or 0 between ticks.
    attempt: AtomicU64,
    after: AtomicU64,
    since: AtomicU64,
    /// Whether it draws the screen after that tick, and does not play one.
    drawing: AtomicBool,
}

impl Default for Beat {
    fn default() -> Self {
        Self {
            attempt: AtomicU64::new(NO_ATTEMPT),
            after: AtomicU64::new(0),
            since: AtomicU64::new(0),
            drawing: AtomicBool::new(false),
        }
    }
}

impl Beat {
    pub(super) fn attempt(&self, number: u64) {
        self.attempt.store(number, Ordering::Relaxed);
    }

    /// Publish the details before the start time. Zero means no work is active.
    pub(super) fn begin(&self, since: Instant, after: u64, drawing: bool) -> Instant {
        self.after.store(after, Ordering::Relaxed);
        self.drawing.store(drawing, Ordering::Relaxed);
        let began = Instant::now();
        let now = (began - since).as_millis();
        self.since
            .store(u64::try_from(now).unwrap_or(0).max(1), Ordering::Release);
        began
    }

    pub(super) fn finish(&self, began: Instant) -> u64 {
        let took = u64::try_from(began.elapsed().as_nanos()).unwrap_or(u64::MAX);
        self.since.store(0, Ordering::Release);
        took
    }

    pub(super) fn hung(&self, now: Duration, most: Duration) -> Option<Moment> {
        let since = self.since.load(Ordering::Acquire);
        (since > 0 && now.saturating_sub(Duration::from_millis(since)) > most)
            .then(|| self.moment())
    }

    /// The attempt this is in, if it is part of the search, and how far that is.
    pub(super) fn moment(&self) -> Moment {
        let attempt = self.attempt.load(Ordering::Relaxed);
        Moment {
            attempt: Some(attempt).filter(|attempt| *attempt != NO_ATTEMPT),
            after: self.after.load(Ordering::Relaxed),
            drawing: self.drawing.load(Ordering::Relaxed),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Beat, Duration, Instant, Moment, NO_ATTEMPT};

    #[test]
    fn an_idle_worker_cannot_report_the_previous_tick_as_hung() {
        let first = Beat::default();
        let other = Beat::default();
        let late = Duration::MAX;
        let limit = Duration::from_secs(5);
        let began = Instant::now();
        first.attempt(11);
        let drawing = first.begin(began, 28, true);
        assert_eq!(first.hung(limit, limit), None);
        assert_eq!(
            first.hung(late, limit),
            Some(Moment {
                attempt: Some(11),
                after: 28,
                drawing: true
            })
        );
        assert_eq!(other.hung(late, limit), None);
        first.finish(drawing);
        assert_eq!(first.hung(late, limit), None);
        first.attempt(NO_ATTEMPT);
        let play = first.begin(began, 0, false);
        assert_eq!(
            first.hung(late, limit),
            Some(Moment {
                attempt: None,
                after: 0,
                drawing: false
            })
        );
        first.finish(play);
    }
}
