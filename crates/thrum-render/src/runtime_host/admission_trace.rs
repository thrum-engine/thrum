//! Opt-in, bounded trace of frame-slot admission and optional report storage.
//!
//! Off by default: the host then pays one branch per poll and submission.
//! Times are host-clock offsets from [`RenderWorld::trace_admission`](crate::runtime::RenderWorld::trace_admission). A queue
//! callback time includes the platform's callback scheduling, so it is never
//! a GPU duration; GPU execution comes only from resolved timestamp queries.

use crate::timing::TimingRefusal;
use crate::{command_recording::Instant, graph::IN_FLIGHT};
use std::{
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

/// What occupies one current frame slot when it is inspected.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SlotPhase {
    /// The slot can take the next render.
    Free,
    /// Its render's queue callback has not been observed.
    Rendering,
    /// The queue callback ran; the host has not collected the render yet.
    Completed,
    /// The render completed and its target is held for its own timing report.
    HeldForReport,
}

/// One current frame slot: its target's occupant and any report it stores.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SlotView {
    /// Target occupancy.
    pub phase: SlotPhase,
    /// Submission occupying the target, if any.
    pub submission: Option<u64>,
    /// Submission whose report the slot's independent storage holds, if any.
    pub stored_report: Option<u64>,
}

/// Why a completed render's optional report did or did not get storage.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReportStorage {
    /// The report moved to independent storage and the target was released.
    Stored,
    /// The report stays with its target until it is collected.
    HeldInSlot,
    /// No storage was free; the report is counted unavailable.
    Refused,
}

/// Outcome of one admitted animation callback, recorded by the platform shell.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum CallbackOutcome {
    /// A frame was submitted; `presented` when the drawable was presented.
    Submitted {
        /// The submission wrote and presented a drawable.
        presented: bool,
    },
    /// Every current frame slot was occupied at admission.
    SlotsOccupied,
    /// The world had no page, or overloaded, so there was nothing to draw.
    World,
    /// The canvas was being configured or had no drawable.
    Surface,
    /// The device was lost, or a replacement was pending.
    Lifecycle,
    /// The renderer declined for another reason, such as repreparation.
    Declined,
}

/// Timing outcome of a published report.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ReportTiming {
    /// The frame requested no timestamps.
    NotRequested,
    /// The device has no timestamp queries.
    Unsupported,
    /// Resolved GPU timings: pass count, sum and span of the timed passes.
    Measured {
        /// Timed passes in the resolved batch.
        passes: u32,
        /// Sum of resolved pass durations, in nanoseconds.
        sum_ns: f64,
        /// Earliest begin to latest end of the timed passes, in nanoseconds.
        span_ns: Option<f64>,
    },
    /// The batch was refused, with the reason the host counted.
    Refused(Option<TimingRefusal>),
}

/// One traced host event, keyed by device generation and submission order.
#[derive(Clone, Debug, PartialEq)]
pub enum AdmissionEvent {
    /// The admission poll ran; slots are as they were after it.
    Admission {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Current slots after the poll.
        slots: [SlotView; IN_FLIGHT],
        /// CPU time of the poll, including collection and resolve submission.
        poll_cpu: Duration,
        /// Submitted frames whose report is not yet published.
        pending_reports: usize,
    },
    /// A platform callback's outcome.
    Callback {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// What the callback did.
        outcome: CallbackOutcome,
    },
    /// A render was submitted to the queue.
    Submitted {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Submission order.
        submission: u64,
        /// Current slot index.
        slot: usize,
        /// Timestamps were requested and recorded.
        timed: bool,
        /// The draw-count copy was armed.
        draw_counts: bool,
    },
    /// The host observed a render's queue callback and collected the render.
    Collected {
        /// Host-clock offset of the collection.
        at: Duration,
        /// Offset at which the queue callback ran, when traced.
        callback_at: Option<Duration>,
        /// Device generation.
        generation: u64,
        /// Submission order.
        submission: u64,
        /// Draw counts were taken at collection, and the CPU time taking them.
        draw_counts: Option<Duration>,
    },
    /// A completed render's report asked for storage.
    Reservation {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Submission order.
        submission: u64,
        /// The outcome.
        storage: ReportStorage,
        /// Free independent report storage before this demand.
        free: usize,
        /// Reports outstanding in storage or held targets before this demand.
        outstanding: usize,
    },
    /// The resolve and map of a timing batch was submitted.
    ResolveSubmitted {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Submission order.
        submission: u64,
    },
    /// A current target became free.
    Released {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Submission that occupied it.
        submission: u64,
        /// Current slot index.
        slot: usize,
    },
    /// A report was published to the host's completed queue, in submission order.
    Published {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Submission order.
        submission: u64,
        /// Its timing outcome.
        timing: ReportTiming,
        /// Raw start and end counters of a refused timestamp pair, and for a
        /// repeated pair its witness: the first repeated pass index, the batch's
        /// repeated and total pairs, and the submission it repeated (its own for
        /// a replay of its own query set).
        refused_pair: Option<[u64; 3]>,
        /// Raw earliest start and latest end counters of a measured batch.
        counters: Option<[u64; 2]>,
        /// The timed pass whose counters were refused.
        refused_pass: Option<Arc<str>>,
        /// The report carries draw counts.
        draw_counts: bool,
    },
    /// A completed sample's cost was offered to the quality governor.
    GovernorObserved {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// Submission order.
        submission: u64,
        /// The offered cost.
        cost: crate::governor::FrameCost,
        /// The policy admitted it for its current revision.
        admitted: bool,
    },
    /// The optional report collection hold was set or cleared.
    CollectionHold {
        /// Host-clock offset.
        at: Duration,
        /// Device generation.
        generation: u64,
        /// The hold is active.
        held: bool,
    },
}

/// A bounded trace with an overflow count.
pub(crate) struct AdmissionTrace {
    epoch: Instant,
    events: Vec<AdmissionEvent>,
    dropped: u64,
    callbacks: Vec<(u64, u64, Arc<AtomicU64>)>,
}

const NOT_RUN: u64 = u64::MAX;

impl AdmissionTrace {
    pub(crate) fn new(capacity: usize) -> Self {
        Self {
            epoch: Instant::now(),
            events: Vec::with_capacity(capacity),
            dropped: 0,
            callbacks: Vec::with_capacity(2 * IN_FLIGHT),
        }
    }

    pub(crate) fn take(&mut self) -> (Vec<AdmissionEvent>, u64) {
        let capacity = self.events.capacity();
        let events = std::mem::replace(&mut self.events, Vec::with_capacity(capacity));
        (events, std::mem::take(&mut self.dropped))
    }

    pub(crate) fn now(&self) -> Duration {
        Instant::now().saturating_duration_since(self.epoch)
    }

    pub(crate) fn push(&mut self, event: AdmissionEvent) {
        if self.events.len() < self.events.capacity() {
            self.events.push(event);
        } else {
            self.dropped += 1;
        }
    }

    /// Register a submission's queue callback stamp.
    pub(crate) fn callback_stamp(&mut self, generation: u64, submission: u64) -> CallbackStamp {
        let stamp = Arc::new(AtomicU64::new(NOT_RUN));
        // Old generations' callbacks are never collected; keep the list bounded.
        if self.callbacks.len() >= 4 * IN_FLIGHT {
            self.callbacks.remove(0);
        }
        self.callbacks
            .push((generation, submission, Arc::clone(&stamp)));
        CallbackStamp {
            epoch: self.epoch,
            stamp,
        }
    }

    pub(crate) fn take_callback(&mut self, generation: u64, submission: u64) -> Option<Duration> {
        let index = self
            .callbacks
            .iter()
            .position(|(g, s, _)| *g == generation && *s == submission)?;
        let (_, _, stamp) = self.callbacks.swap_remove(index);
        let nanos = stamp.load(Ordering::Acquire);
        (nanos != NOT_RUN).then(|| Duration::from_nanos(nanos))
    }
}

/// Written once by a queue callback with its host-clock offset.
pub(crate) struct CallbackStamp {
    epoch: Instant,
    stamp: Arc<AtomicU64>,
}

impl CallbackStamp {
    pub(crate) fn ran(&self) {
        let at = Instant::now().saturating_duration_since(self.epoch);
        self.stamp.store(
            u64::try_from(at.as_nanos()).unwrap_or(NOT_RUN - 1),
            Ordering::Release,
        );
    }
}

/// The timing outcome a published sample carries.
pub(crate) fn report_timing(
    sample: &super::sample::FrameSample,
    supported: bool,
    refusal: Option<TimingRefusal>,
) -> ReportTiming {
    if !sample.timing_requested {
        return ReportTiming::NotRequested;
    }
    if !supported {
        return ReportTiming::Unsupported;
    }
    match &sample.gpu_pass_ns {
        Some(timings) => ReportTiming::Measured {
            passes: u32::try_from(timings.passes().len()).unwrap_or(u32::MAX),
            sum_ns: timings.passes().iter().map(|pass| pass.nanoseconds).sum(),
            span_ns: timings.timed_pass_span_nanoseconds(),
        },
        None => ReportTiming::Refused(refusal),
    }
}

type Trace = Option<Box<AdmissionTrace>>;

pub(crate) fn collected(
    trace: &mut Trace,
    generation: u64,
    sample: &super::sample::FrameSample,
    counted: bool,
    taking: Option<Duration>,
) {
    let (Some(trace), Some(taking)) = (trace, taking) else {
        return;
    };
    let at = trace.now();
    let callback_at = trace.take_callback(generation, sample.submission_order);
    trace.push(AdmissionEvent::Collected {
        at,
        callback_at,
        generation,
        submission: sample.submission_order,
        draw_counts: (!counted && sample.camera_culling.is_some())
            .then(|| at.saturating_sub(taking)),
    });
}

pub(crate) fn refused(
    trace: &mut Trace,
    generation: u64,
    sample: &super::sample::FrameSample,
    outstanding: usize,
) {
    if let Some(trace) = trace {
        let at = trace.now();
        trace.push(AdmissionEvent::Reservation {
            at,
            generation,
            submission: sample.submission_order,
            storage: ReportStorage::Refused,
            free: 0,
            outstanding,
        });
    }
}

/// `[free, outstanding]` before this demand; `released` names a freed current slot.
pub(crate) fn stored(
    trace: &mut Trace,
    generation: u64,
    submission: u64,
    held: bool,
    [free, outstanding]: [usize; 2],
    released: Option<usize>,
) {
    let Some(trace) = trace else {
        return;
    };
    let at = trace.now();
    trace.push(AdmissionEvent::ResolveSubmitted {
        at,
        generation,
        submission,
    });
    trace.push(AdmissionEvent::Reservation {
        at,
        generation,
        submission,
        storage: if held {
            ReportStorage::HeldInSlot
        } else {
            ReportStorage::Stored
        },
        free,
        outstanding,
    });
    if let Some(slot) = released {
        trace.push(AdmissionEvent::Released {
            at,
            generation,
            submission,
            slot,
        });
    }
}

pub(crate) fn published(
    trace: &mut Trace,
    generation: u64,
    sample: &super::sample::FrameSample,
    timing: ReportTiming,
    (refused_pair, refused_pass): (Option<[u64; 3]>, Option<Arc<str>>),
) {
    if let Some(trace) = trace {
        let at = trace.now();
        trace.push(AdmissionEvent::Published {
            at,
            generation,
            submission: sample.submission_order,
            timing,
            refused_pair,
            refused_pass,
            counters: None,
            draw_counts: sample.camera_culling.is_some(),
        });
    }
}

pub(crate) fn governor_observed(
    trace: &mut Trace,
    generation: u64,
    sample: &super::sample::FrameSample,
    observed: Option<(crate::governor::FrameCost, bool)>,
) {
    if let (Some(trace), Some((cost, admitted))) = (trace, observed) {
        let at = trace.now();
        trace.push(AdmissionEvent::GovernorObserved {
            at,
            generation,
            submission: sample.submission_order,
            cost,
            admitted,
        });
    }
}

pub(crate) fn released(trace: &mut Trace, generation: u64, submission: u64, slot: usize) {
    if let Some(trace) = trace {
        let at = trace.now();
        trace.push(AdmissionEvent::Released {
            at,
            generation,
            submission,
            slot,
        });
    }
}

/// How completed browser frames release their targets and what optional work
/// rides with them.
#[derive(Clone, Copy, Debug)]
pub(crate) struct AdmissionPolicy {
    /// A completed render frees its target before its optional report is read;
    /// a report without storage is counted unavailable. The browser default.
    pub(crate) release_targets_before_reports: bool,
    /// Copy and map camera draw counts with each culled frame.
    pub(crate) draw_counts_requested: bool,
    /// Delayed-delivery control: optional report collection is held.
    pub(crate) report_collection_held: bool,
}

impl Default for AdmissionPolicy {
    fn default() -> Self {
        Self {
            release_targets_before_reports: cfg!(target_arch = "wasm32"),
            draw_counts_requested: true,
            report_collection_held: false,
        }
    }
}
