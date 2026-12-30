//! Inspect or trace a host without polling, reserving or releasing any slot.

use super::{
    FrameSlot, FrameWorld, RenderWorld, SceneSource,
    admission_trace::{AdmissionEvent, AdmissionTrace, CallbackOutcome, SlotPhase, SlotView},
};
use crate::graph::IN_FLIGHT;
use std::time::Duration;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Start a bounded admission trace of `capacity` events, replacing any
    /// earlier one, or stop tracing with zero.
    pub fn trace_admission(&mut self, capacity: usize) {
        self.admission_trace = (capacity > 0).then(|| Box::new(AdmissionTrace::new(capacity)));
    }

    /// Take the traced events and the count dropped at capacity, keeping the
    /// trace running with its clock.
    pub fn take_admission_trace(&mut self) -> Option<(Vec<AdmissionEvent>, u64)> {
        Some(self.admission_trace.as_mut()?.take())
    }

    /// Record a platform callback outcome in an active trace.
    pub fn trace_callback(&mut self, outcome: CallbackOutcome) {
        let generation = self.generation;
        if let Some(trace) = &mut self.admission_trace {
            let at = trace.now();
            trace.push(AdmissionEvent::Callback {
                at,
                generation,
                outcome,
            });
        }
    }

    /// Copy and map camera draw counts with each culled frame. On by default.
    /// Off, frames carry no [`super::FrameSample::camera_culling`] and record
    /// no count copy or map.
    pub fn set_draw_counts_requested(&mut self, requested: bool) {
        self.admission.draw_counts_requested = requested;
    }

    /// Whether culled frames copy and map their draw counts.
    #[must_use]
    pub fn draw_counts_requested(&self) -> bool {
        self.admission.draw_counts_requested
    }

    /// Delay collection of optional timing reports, as a late map delivery
    /// would, until released. GPU work, maps and validation are unchanged.
    /// For delayed-delivery controls; never used on the ordinary path.
    #[doc(hidden)]
    pub fn hold_report_collection(&mut self, held: bool) {
        self.admission.report_collection_held = held;
        self.trace_event(|at, generation| AdmissionEvent::CollectionHold {
            at,
            generation,
            held,
        });
    }

    /// Current slots as an admission trace would record them.
    #[must_use]
    pub fn slot_views(&self) -> [SlotView; IN_FLIGHT] {
        std::array::from_fn(|index| {
            self.active.slots.get(index).map_or(
                SlotView {
                    phase: SlotPhase::Free,
                    submission: None,
                    stored_report: None,
                },
                FrameSlot::trace_view,
            )
        })
    }

    pub(super) fn trace_event(&mut self, event: impl FnOnce(Duration, u64) -> AdmissionEvent) {
        let generation = self.generation;
        if let Some(trace) = &mut self.admission_trace {
            let at = trace.now();
            trace.push(event(at, generation));
        }
    }

    pub(super) fn trace_admission_poll(&mut self, started: Option<Duration>) {
        let Some(started) = started else {
            return;
        };
        let slots = self.slot_views();
        let pending_reports = self.pending_frames();
        self.trace_event(|at, generation| AdmissionEvent::Admission {
            at,
            generation,
            slots,
            poll_cpu: at.saturating_sub(started),
            pending_reports,
        });
    }

    pub(super) fn trace_started(&self) -> Option<Duration> {
        self.admission_trace.as_ref().map(|trace| trace.now())
    }
}
