//! One play requested by the worklet for a frame-addressed observation.

use crate::PlayNumber;
use std::num::NonZeroUsize;

pub(super) struct PlayObservation {
    number: PlayNumber,
    sample: Option<(u64, f32, Option<NonZeroUsize>)>,
}

impl PlayObservation {
    pub(super) const fn new(number: PlayNumber) -> Self {
        Self {
            number,
            sample: None,
        }
    }

    pub(super) const fn sample(&self) -> Option<(u64, f32, Option<NonZeroUsize>)> {
        self.sample
    }

    pub(super) fn record(
        &mut self,
        number: PlayNumber,
        frame: u64,
        pitch: f32,
        limit: Option<NonZeroUsize>,
    ) {
        if self.number == number {
            self.sample = Some((frame, pitch, limit));
        }
    }
}
