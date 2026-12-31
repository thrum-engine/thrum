//! Completed reports are published in submission order, even when a slot
//! or device is retired before an earlier timing readback becomes ready.

use crate::{graph::IN_FLIGHT, runtime_host::sample::FrameSample};
use std::collections::VecDeque;

pub(super) const NUMBERED_REPORT_LIMIT: usize = 3;

/// Numbered-frame capacity at the most recent host poll, before drawable acquisition.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct NumberedFrameAdmission {
    /// Submitted frames without a published report, including retiring surfaces.
    pub pending_reports: usize,
    /// Active and retiring submissions whose rendering has not been retired.
    pub rendering: usize,
    /// A current target is reusable and the render bound allows another submission.
    pub render_slot_available: bool,
}

impl NumberedFrameAdmission {
    pub(super) fn from_occupancy(
        pending_reports: usize,
        rendering: usize,
        free_target: bool,
    ) -> Self {
        Self {
            pending_reports,
            rendering,
            render_slot_available: free_target && rendering < IN_FLIGHT,
        }
    }

    /// Whether a report can be reserved, independent of target availability.
    #[must_use]
    pub const fn report_capacity_available(self) -> bool {
        self.pending_reports < NUMBERED_REPORT_LIMIT
    }

    /// Whether both a render slot and report capacity are available.
    #[must_use]
    pub const fn can_submit(self) -> bool {
        self.render_slot_available && self.report_capacity_available()
    }
}
/// The current occupant of a reusable presentation slot on the Mac.
#[cfg(target_os = "macos")]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameSlotObservation {
    /// Queue submission occupying this slot.
    pub submission: u64,
    /// The queue completion callback has been observed. Its delivery can lag
    /// the GPU and must not be read as a device timestamp.
    pub completion_observed: bool,
}

/// A poll that observed a completion or retired an occupied Mac frame slot.
#[cfg(target_os = "macos")]
pub struct FrameSlotPoll {
    /// Start of the host observation.
    pub start: std::time::Instant,
    /// End of the host observation.
    pub end: std::time::Instant,
    /// Slots inspected before polling.
    pub before: [Option<FrameSlotObservation>; IN_FLIGHT],
    /// Slots inspected after retirement and timing readback processing.
    pub after: [Option<FrameSlotObservation>; IN_FLIGHT],
}

// A native governor can have one detached timing report per render slot.
// Released browser targets can also have one stored report per render slot.
pub(super) const COMPLETED_REPORTS: usize = 2 * IN_FLIGHT;

pub(super) struct Completed {
    queue: VecDeque<FrameSample>,
    dropped: u64,
}

impl Completed {
    pub(super) fn new() -> Self {
        Self {
            queue: VecDeque::with_capacity(COMPLETED_REPORTS),
            dropped: 0,
        }
    }

    pub(super) fn dropped(&self) -> u64 {
        self.dropped
    }

    pub(super) fn pending(&self) -> impl ExactSizeIterator<Item = &FrameSample> {
        self.queue.iter()
    }

    pub(super) fn retire(&mut self, in_flight: usize) {
        let discarded = in_flight.saturating_add(self.pending().len());
        self.dropped = self
            .dropped
            .saturating_add(u64::try_from(discarded).unwrap_or(u64::MAX));
        self.queue.clear();
    }
    pub(super) fn retain(&mut self, sample: FrameSample) {
        let queue = &mut self.queue;
        if queue.len() == COMPLETED_REPORTS {
            // A measured report outranks an untimed one: a stored report published
            // late, behind later untimed frames, must not be the one dropped.
            let untimed = queue
                .iter()
                .rposition(|queued| queued.gpu_pass_ns.is_none());
            if sample.gpu_pass_ns.is_some()
                && let Some(index) = untimed
            {
                queue.remove(index);
                self.dropped += 1;
            } else if queue
                .front()
                .is_some_and(|oldest| sample.submission_order <= oldest.submission_order)
            {
                self.dropped += 1;
                return;
            } else {
                queue.pop_front();
                self.dropped += 1;
            }
        }
        let insert = queue
            .iter()
            .position(|prior| prior.submission_order > sample.submission_order)
            .unwrap_or(queue.len());
        queue.insert(insert, sample);
    }

    pub(super) fn pop_before(&mut self, oldest_pending: Option<u64>) -> Option<FrameSample> {
        let queue = &mut self.queue;
        queue
            .front()
            .is_some_and(|sample| {
                oldest_pending.is_none_or(|pending| sample.submission_order < pending)
            })
            .then(|| queue.pop_front())
            .flatten()
    }
}
