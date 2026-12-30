//! Stop a host once and let the links report the result before exit.
//! The caller owns the signals, session and links.
use std::time::Duration;

/// The contract allows five seconds from a stop to exit. A connected player normally closes on
/// the stopped reason long before this, which ends the wait at once.
const DRAIN: Duration = Duration::from_secs(4);

pub(super) struct Limits {
    pub(super) empty: Duration,
    pub(super) longest: Duration,
}

pub(super) struct Shutdown {
    limits: Option<Limits>,
    empty_since: Option<Duration>,
    stopped_at: Option<Duration>,
}

impl Shutdown {
    pub(super) const fn new(limits: Option<Limits>) -> Self {
        Self {
            limits,
            empty_since: None,
            stopped_at: None,
        }
    }

    pub(super) const fn managed(&self) -> bool {
        self.limits.is_some()
    }

    /// A stop is requested once. A seat is held by a connected player
    /// and by one away inside the grace. Count empty time only after the report.
    pub(super) fn stop(&mut self, elapsed: Duration, empty: bool, requested: bool) -> bool {
        if self.stopped_at.is_some() {
            return false;
        }
        if empty {
            self.empty_since.get_or_insert(elapsed);
        } else {
            self.empty_since = None;
        }
        let spent = self.limits.as_ref().is_some_and(|limits| {
            elapsed >= limits.longest
                || self
                    .empty_since
                    .is_some_and(|since| elapsed.saturating_sub(since) >= limits.empty)
        });
        if spent || requested {
            self.stopped_at = Some(elapsed);
            return true;
        }
        false
    }

    /// Leave as soon as every player has been told, or after the final wait.
    pub(super) fn drained(&self, elapsed: Duration, no_links: bool) -> bool {
        self.stopped_at
            .is_some_and(|at| no_links || elapsed.saturating_sub(at) >= DRAIN)
    }
}

#[cfg(test)]
mod tests;
