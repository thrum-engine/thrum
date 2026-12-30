//! Opt-in admission trace and profiler delivery record for frame-slot diagnosis.
//!
//! The host's admission trace and this shell's profiler intake record are kept
//! apart: the trace says which submissions had report storage, the intake
//! record says which samples the live profiler actually received.

use thrum_render::runtime::FrameSample;

/// One completed sample offered to the live profiler window, before eviction.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProfileIntake {
    /// Device generation the shell was on when the sample was drained.
    pub generation: u64,
    /// The sample's submission order.
    pub submission: u64,
    /// The profiler window took the sample.
    pub accepted: bool,
    /// The sample requested timestamps.
    pub timing_requested: bool,
    /// The sample's timing batch was refused.
    pub timing_fault: bool,
    /// Resolved timed passes, their sum and span in nanoseconds.
    pub timing: Option<(u32, f64, Option<f64>)>,
    /// The device generation and submission recorded in the resolved batch.
    pub timing_frame: Option<(u64, u64)>,
}

/// Keep the same bounded capacity when a reader takes a batch.
#[derive(Default)]
pub(super) struct Intake {
    records: Option<Vec<ProfileIntake>>,
}

impl Intake {
    pub(super) fn begin(&mut self, capacity: usize) {
        self.records = (capacity > 0).then(|| Vec::with_capacity(capacity));
    }

    pub(super) fn take(&mut self) -> Vec<ProfileIntake> {
        self.records.as_mut().map_or_else(Vec::new, |records| {
            let capacity = records.capacity();
            std::mem::replace(records, Vec::with_capacity(capacity))
        })
    }

    pub(super) fn record(&mut self, sample: &FrameSample, accepted: bool, generation: u64) {
        let Some(intake) = self.records.as_mut() else {
            return;
        };
        if intake.len() == intake.capacity() {
            return;
        }
        let timings = sample.gpu_pass_ns.as_ref();
        intake.push(ProfileIntake {
            generation,
            submission: sample.submission_order,
            accepted,
            timing_requested: sample.timing_requested,
            timing_fault: sample.timing_fault,
            timing: timings.map(|timings| {
                (
                    u32::try_from(timings.passes().len()).unwrap_or(u32::MAX),
                    timings.passes().iter().map(|pass| pass.nanoseconds).sum(),
                    timings.timed_pass_span_nanoseconds(),
                )
            }),
            timing_frame: timings
                .and_then(thrum_render::timing::SceneGpuTimings::frame)
                .map(|frame| (frame.device_generation, frame.submission_order)),
        });
    }
}
