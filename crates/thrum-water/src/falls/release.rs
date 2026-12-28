//! Each boundary change travels with the water released from the lip.
//! The first observation is an already running river. A later dry survey
//! occupies its own interval, even though it has no geometry or power.
use std::collections::VecDeque;
use std::sync::Arc;

// At most one new set of paths per 1/15 s. Each path is evaluated at
// display or simulation time, never advanced by the number of pictures.
const INTERVAL: f64 = 1.0 / 15.0;
pub(super) const LIMIT: usize = 32;

struct Release<T> {
    since: f64,
    delay: f64,
    size: usize,
    paths: Arc<T>,
}

impl<T> Clone for Release<T> {
    fn clone(&self) -> Self {
        Self {
            since: self.since,
            delay: self.delay,
            size: self.size,
            paths: Arc::clone(&self.paths),
        }
    }
}

/// Ages of the water released between two observations, in seconds.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ages {
    pub(super) youngest: f64,
    pub(super) oldest: f64,
}

impl Ages {
    /// Integrate one smooth, causal contact response over this interval.
    /// Two successive constant releases have total weight one.
    pub(super) fn share(self, travel: f64, duration: f64) -> f64 {
        let response = |age: f64| {
            let t = ((age - travel) / duration).clamp(0.0, 1.0);
            t * t * (3.0 - 2.0 * t)
        };
        response(self.oldest) - response(self.youngest)
    }

    /// Mean contact over the simulated step ending now. Integrating the
    /// cubic response gives the same amount at every stock cadence.
    pub(super) fn mean(self, travel: f64, duration: f64, step: f64) -> f64 {
        if step <= 0. {
            return self.share(travel, duration);
        }
        let integral = |x: f64| {
            let t = (x / duration).clamp(0., 1.);
            duration * t * t * t * (1. - 0.5 * t) + (x - duration).max(0.)
        };
        let response = |age: f64| {
            let x = age - travel;
            if x <= 0. {
                0.
            } else if x >= step + duration {
                1.
            } else {
                (integral(x) - integral(x - step)) / step
            }
        };
        (response(self.oldest) - response(self.youngest)).clamp(0., 1.)
    }
}

/// One recorded set of paths may be discarded, for example after a capture.
pub(super) struct Releases<T> {
    accepted: VecDeque<Release<T>>,
    recorded: Option<VecDeque<Release<T>>>,
}

impl<T> Default for Releases<T> {
    fn default() -> Self {
        Self {
            accepted: VecDeque::new(),
            recorded: None,
        }
    }
}

impl<T> Releases<T> {
    pub(super) fn unsubmitted(&self) -> bool {
        self.recorded.is_some()
    }

    pub(super) fn submitted(&mut self, advance: bool) {
        if let Some(history) = self.recorded.take()
            && advance
        {
            self.accepted = history;
        }
    }

    pub(super) fn moving(&self) -> bool {
        self.accepted.len() > 1
    }

    // A survey is expensive. A change before the next release slot
    // would be superseded without ever entering the stream.
    pub(super) fn due(&self, now: f64) -> bool {
        self.accepted
            .back()
            .is_none_or(|last| now + 1e-8 >= last.since + INTERVAL)
    }

    pub(super) fn record(
        &mut self,
        now: f64,
        reset: bool,
        change: Option<(T, f64, usize)>,
        capacity: usize,
    ) {
        let mut history = if reset {
            VecDeque::new()
        } else {
            self.accepted.clone()
        };
        if let Some((paths, delay, size)) = change {
            // Supersede an edit waiting for its sampling slot. Never change
            // the start time of water that has already left the lip.
            history.pop_back_if(|p| p.since >= now - 1e-8);
            let since = history
                .back()
                .map_or(f64::NEG_INFINITY, |last| now.max(last.since + INTERVAL));
            history.push_back(Release {
                since,
                delay,
                size,
                paths: Arc::new(paths),
            });
        }
        while history.len() > 1 {
            let first = &history[0];
            let next = &history[1];
            if now < next.since + first.delay.max(next.delay) {
                break;
            }
            history.pop_front();
        }
        if let Some(first) = history.front_mut() {
            first.since = f64::NEG_INFINITY;
        }
        let mut count = history.iter().map(|p| p.size).sum::<usize>();
        while history.len() > LIMIT || count > capacity {
            let Some(size) = Self::remove_sample(&mut history) else {
                break;
            };
            count -= size;
        }
        self.recorded = Some(history);
    }

    /// Under pressure from a finite draw or source buffer, coarsen the
    /// history first, without dropping a whole column from the waterfall.
    pub(super) fn coarsen(&mut self) -> bool {
        Self::remove_sample(self.recorded.as_mut().expect("recorded paths")).is_some()
    }

    fn remove_sample(history: &mut VecDeque<Release<T>>) -> Option<usize> {
        if history.len() < 2 {
            return None;
        }
        if history.len() == 2 {
            let size = history.pop_front()?.size;
            history[0].since = f64::NEG_INFINITY;
            return Some(size);
        }
        // Keep the first and latest states. Prefer dense samples
        // inside a run to the observation where a gate opened or
        // closed. Balance the spacing on both sides of each gap.
        let priority = |i: usize| {
            let boundary = (history[i - 1].size == 0) != (history[i].size == 0);
            let away = history[i + 1].since - history[i - 1].since;
            (boundary, away)
        };
        let i = (1..history.len() - 1).min_by(|&a, &b| {
            let (x, dx) = priority(a);
            let (y, dy) = priority(b);
            x.cmp(&y).then_with(|| dx.total_cmp(&dy))
        })?;
        history.remove(i).map(|p| p.size)
    }

    pub(super) fn samples(&self, now: f64) -> impl Iterator<Item = (Ages, &T)> {
        let history = self.recorded.as_ref().unwrap_or(&self.accepted);
        let mut youngest = f64::NEG_INFINITY;
        history.iter().rev().filter_map(move |release| {
            let oldest = now - release.since;
            if oldest < 0.0 {
                return None;
            }
            let ages = Ages { youngest, oldest };
            youngest = oldest;
            Some((ages, release.paths.as_ref()))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(water: &Releases<f64>, now: f64, delay: f64) -> f64 {
        water
            .samples(now)
            .map(|(ages, q)| q * ages.share(delay, 0.06))
            .sum()
    }

    #[test]
    fn opening_a_dry_gate_and_closing_it_before_arrival_still_delivers_the_pulse() {
        let mut water = Releases::default();
        for (now, q) in [(0., 0.), (0.25, 4.), (0.50, 0.)] {
            water.record(now, false, Some((q, 0.86, 1)), 4);
            water.submitted(true);
        }
        assert!(water.moving());
        assert_eq!(sample(&water, 1.04, 0.80), 0.);
        assert!((sample(&water, 1.08, 0.80) - 2.).abs() < 1e-10);
        assert_eq!(sample(&water, 1.24, 0.80), 4.);
        assert_eq!(sample(&water, 1.37, 0.80), 0.);
        // The second receiver is lower, but gets the same volume.
        let volume = |flight| {
            (0..2000)
                .map(|i| sample(&water, f64::from(i) * 0.001, flight) * 0.001)
                .sum::<f64>()
        };
        for flight in [0.2, 0.8] {
            assert!((volume(flight) - 1.).abs() < 1e-10);
        }
    }

    #[test]
    fn a_rejected_cut_cannot_empty_the_stream_or_fill_it_early() {
        let mut water = Releases::default();
        water.record(0., false, Some((2., 1., 1)), 4);
        assert_eq!(sample(&water, 0., 0.75), 2.);
        water.submitted(true);
        water.record(1., false, Some((0., 0., 0)), 4);
        water.submitted(true);
        water.record(1.1, true, Some((5., 1., 1)), 4);
        assert!(water.unsubmitted());
        assert_eq!(sample(&water, 1.1, 0.75), 5.);
        water.submitted(false);
        assert_eq!(sample(&water, 1.1, 0.75), 2.);
        assert_eq!(sample(&water, 1.9, 0.75), 0.);
    }

    #[test]
    fn fallback_keeps_the_older_end_of_a_long_route() {
        let mut water = Releases::default();
        for (now, q) in [(0., 1.), (0.1, 2.), (0.2, 3.)] {
            water.record(now, false, Some((q, 1.3, 1)), 4);
            water.submitted(true);
        }
        water.record(0.25, false, None, 4);
        assert!(water.coarsen());
        assert_eq!(sample(&water, 0.25, 0.8), 1.);
        assert_eq!(sample(&water, 1.2, 0.8), 3.);
        water.submitted(false);
        assert_eq!(sample(&water, 0.99, 0.8), 2.);
    }

    #[test]
    fn dense_updates_on_a_long_flight_keep_the_opening_and_the_dry_interval() {
        let mut water = Releases::default();
        for n in 0..=50 {
            let wet = (1..=16).contains(&n) || n >= 19;
            let now = f64::from(n) * 0.10;
            water.record(
                now,
                false,
                Some((if wet { 2. } else { 0. }, 6., usize::from(wet))),
                12,
            );
            water.submitted(true);
        }
        for (now, expected) in [(6.05, 0.), (6.2, 2.), (7.8, 0.), (8.0, 2.)] {
            assert!((sample(&water, now, 6.) - expected).abs() < 1e-8);
        }
    }

    #[test]
    fn continuing_edits_do_not_create_more_water_or_lose_the_end_of_a_route() {
        let mut water = Releases::default();
        for i in 0..700 {
            let now = f64::from(i) / 120.;
            water.record(now, false, Some((3., 1.2, 1)), 32);
            assert!((sample(&water, now, 0.74) - 3.).abs() < 1e-10);
            water.submitted(true);
            assert!(water.accepted.len() <= LIMIT);
        }
        water.record(8., false, None, 32);
        water.submitted(true);
        assert!(!water.moving());
        assert_eq!(sample(&water, 8., 0.74), 3.);
    }
}
