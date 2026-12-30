//! One render target and the reports that may outlive its occupancy.
//! Only the slot changes between free, rendering and resolving. The host
//! chooses publication order across the active and retiring slot rings.

mod surface;

use super::{
    admission_trace::{SlotPhase, SlotView},
    sample::FrameSample,
};
use crate::{
    error::frame::FrameError,
    features::frame_timing::{SceneTimingLayout, validate_pass_timings},
    graph::IN_FLIGHT,
    resources::presentation::PresentationBinding,
    runtime_host::renderer::{FrameTarget, PreparedRenderer},
    sprite::graph::validate_sprite_timings,
    timing::{
        FrameCounters, GpuTimings, TimingError, TimingFrame, TimingRecords, TimingRefusal,
        TimingStats,
    },
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

enum SlotState {
    Free,
    Rendering(FrameSample),
    Resolving(FrameSample),
}

pub(crate) struct FrameSlot {
    pub(super) target: FrameTarget,
    pub(super) presentation: Option<PresentationBinding>,
    timing: FrameTimingBatch,
    deferred_timing: Option<DeferredFrameTiming>,
    timing_records: TimingRecords,
    /// Counters this slot's query set last resolved, one entry per pass pair.
    resolved_counters: Vec<[u64; 2]>,
    render_done: Arc<AtomicBool>,
    state: SlotState,
}

struct FrameTimingBatch {
    queries: GpuTimings,
    layout: Option<SceneTimingLayout>,
    metadata: Option<FrameTimingMetadata>,
    readback: bool,
    /// Raw start and end of the last pair this batch refused, and the repeat
    /// witness when it repeated an earlier pair.
    refused_pair: Option<[u64; 3]>,
    /// The timed pass that pair belonged to.
    refused_pass: Option<Arc<str>>,
}

struct DeferredFrameTiming {
    batch: FrameTimingBatch,
    sample: Option<FrameSample>,
}

pub(super) struct ResolvedReport {
    pub(super) sample: FrameSample,
    pub(super) refused_pair: Option<[u64; 3]>,
    pub(super) refused_pass: Option<Arc<str>>,
}

/// Bounded borrows for a scene or surface encoder. The caller cannot
/// change slot occupancy or the report still mapping in the spare.
pub(super) struct Encoding<'a> {
    pub(super) target: &'a FrameTarget,
    presentation: Option<&'a PresentationBinding>,
    pub(super) timings: Option<&'a mut GpuTimings>,
}

impl FrameSlot {
    pub(crate) fn bind(
        &mut self,
        bind: impl FnOnce(&mut FrameTarget) -> Result<Option<PresentationBinding>, FrameError>,
    ) -> Result<(), FrameError> {
        self.presentation = bind(&mut self.target)?;
        Ok(())
    }

    pub(crate) fn new(
        target: FrameTarget,
        timing_layout: Option<SceneTimingLayout>,
        timings: GpuTimings,
        device: &wgpu::Device,
    ) -> Self {
        let graph_passes = match &target {
            FrameTarget::ThreeD(target) => target.timing_metadata_capacity(),
            FrameTarget::TwoD(target) => target.timing_metadata_capacity(),
        };
        // Governed 3D releases the render slot while a separate batch maps.
        let three_d = matches!(&target, FrameTarget::ThreeD(_));
        let deferred_readback = three_d && timings.is_enabled();
        // The numbered Mac path also queues reports when the device has
        // no query support. Its spare then owns no buffers or metadata.
        let deferred_report = deferred_readback || (three_d && cfg!(target_os = "macos"));
        let metadata = || FrameTimingMetadata::new(graph_passes);
        let deferred_timing = if deferred_report {
            let queries = timings.spare_readback(device);
            Some(DeferredFrameTiming {
                batch: FrameTimingBatch {
                    queries,
                    layout: None,
                    metadata: deferred_readback.then(metadata),
                    readback: false,
                    refused_pair: None,
                    refused_pass: None,
                },
                sample: None,
            })
        } else {
            None
        };
        let timing_records = if timings.is_enabled() {
            // The host can queue IN_FLIGHT samples while callers hold earlier reports.
            TimingRecords::new(2 * IN_FLIGHT + 1, timings.capacity() as usize, graph_passes)
        } else {
            TimingRecords::new(0, 0, 0)
        };
        let resolved_counters = vec![[0; 2]; timings.capacity() as usize];
        Self {
            target,
            presentation: None,
            timing: FrameTimingBatch {
                queries: timings,
                layout: timing_layout,
                metadata: deferred_readback.then(metadata),
                readback: false,
                refused_pair: None,
                refused_pass: None,
            },
            deferred_timing,
            timing_records,
            resolved_counters,
            render_done: Arc::new(AtomicBool::new(false)),
            state: SlotState::Free,
        }
    }

    pub(super) fn encoding(&mut self, timed: bool) -> Encoding<'_> {
        Encoding {
            target: &self.target,
            presentation: self.presentation.as_ref(),
            timings: timed.then_some(&mut self.timing.queries),
        }
    }

    pub(super) fn is_free(&self) -> bool {
        matches!(self.state, SlotState::Free)
    }
    pub(super) fn is_rendering(&self) -> bool {
        matches!(self.state, SlotState::Rendering(_))
    }

    pub(super) fn begin_rendering(&mut self, sample: FrameSample) {
        debug_assert!(self.is_free());
        self.state = SlotState::Rendering(sample);
    }

    pub(super) fn take_completed_render(&mut self) -> Option<FrameSample> {
        if self.is_rendering() && self.completion_observed() {
            self.take_rendering()
        } else {
            None
        }
    }

    fn take_rendering(&mut self) -> Option<FrameSample> {
        match std::mem::replace(&mut self.state, SlotState::Free) {
            SlotState::Rendering(sample) => Some(sample),
            state => {
                self.state = state;
                None
            }
        }
    }

    pub(super) fn begin_resolving(&mut self, sample: FrameSample) {
        debug_assert!(self.is_free());
        self.state = SlotState::Resolving(sample);
    }

    fn take_resolving(&mut self) -> Option<FrameSample> {
        match std::mem::replace(&mut self.state, SlotState::Free) {
            SlotState::Resolving(sample) => Some(sample),
            state => {
                self.state = state;
                None
            }
        }
    }

    pub(super) fn arm_completion(&mut self) -> impl FnOnce() + Send + 'static + use<> {
        self.render_done.store(false, Ordering::Release);
        let done = Arc::clone(&self.render_done);
        move || done.store(true, Ordering::Release)
    }

    pub(super) fn completion_observed(&self) -> bool {
        self.render_done.load(Ordering::Acquire)
    }

    pub(super) fn queries_mut(&mut self) -> &mut GpuTimings {
        &mut self.timing.queries
    }

    pub(super) fn pending_frame(&self) -> Option<TimingFrame> {
        self.timing.queries.pending_frame()
    }

    pub(super) fn has_queries(&self) -> bool {
        self.timing.queries.is_enabled()
    }

    pub(super) fn take_refusal(&mut self) -> (Option<[u64; 3]>, Option<Arc<str>>) {
        (
            self.timing.refused_pair.take(),
            self.timing.refused_pass.take(),
        )
    }

    pub(super) fn refuse_timing(
        &mut self,
        sample: &mut FrameSample,
        stats: &mut TimingStats,
        error: TimingError,
        device: &wgpu::Device,
    ) -> TimingRefusal {
        let refusal = self.timing.refuse_timing(sample, stats, error);
        self.timing.queries.recover_readback(device);
        refusal
    }

    #[cfg(all(target_os = "macos", feature = "test-support"))]
    pub(super) fn hold_report(
        &mut self,
        submission: u64,
    ) -> Option<crate::timing::held_mapping::HeldMapping> {
        let deferred = self.deferred_timing.as_mut()?;
        (deferred.sample.as_ref()?.submission_order == submission)
            .then(|| crate::timing::held_mapping::hold_mapping(&mut deferred.batch.queries))
    }

    /// The caller has already selected the oldest submission across both rings.
    /// Keep a pending report in place until its map resolves or is refused.
    pub(super) fn collect_report(
        &mut self,
        device: &wgpu::Device,
        generation: u64,
        stats: &mut TimingStats,
        counters: &mut FrameCounters,
        deferred: bool,
        numbered: bool,
    ) -> Option<ResolvedReport> {
        let (batch, sample) = if deferred {
            let deferred = self.deferred_timing.as_mut()?;
            (&mut deferred.batch, deferred.sample.as_mut()?)
        } else {
            let SlotState::Resolving(sample) = &mut self.state else {
                // The oldest render has not completed yet.
                return None;
            };
            sample.camera_culling = sample
                .camera_culling
                .or_else(|| self.target.take_culling_counts_if_3d());
            (&mut self.timing, sample)
        };
        batch.refused_pair = None;
        batch.refused_pass = None;
        counters.last_repeat = None;
        if batch.queries.pending_frame().is_some()
            && !batch.collect_or_refuse(
                device,
                generation,
                &self.target,
                &mut self.timing_records,
                sample,
                stats,
                (counters, &mut self.resolved_counters),
            )
        {
            return None;
        }
        let mut refused_pair = batch.refused_pair.take();
        let refused_pass = batch.refused_pass.take();
        if let (Some(pair), Some((index, previous))) =
            (refused_pair.as_mut(), counters.last_repeat.take())
        {
            // A pair repeated from an earlier submission: the first repeated pass, how many of the batch's
            // pairs repeated, and the earlier submission.
            pair[2] = (u64::from(index) << 48)
                | (u64::from(counters.repeats.min(0xff)) << 40)
                | (u64::from(counters.pair.min(0xff)) << 32)
                | (previous & 0xffff_ffff);
        }
        let sample = if deferred {
            let sample = self
                .deferred_timing
                .as_mut()
                .and_then(|timing| timing.sample.take())?;
            if numbered {
                self.defer_waiting_report();
            }
            sample
        } else {
            self.take_resolving()?
        };

        Some(ResolvedReport {
            sample,
            refused_pair,
            refused_pass,
        })
    }
}

impl FrameSlot {
    pub(super) fn trace_view(&self) -> SlotView {
        let (phase, submission) = match &self.state {
            SlotState::Free => (SlotPhase::Free, None),
            SlotState::Rendering(sample) => (
                if self.render_done.load(Ordering::Acquire) {
                    SlotPhase::Completed
                } else {
                    SlotPhase::Rendering
                },
                Some(sample.submission_order),
            ),
            SlotState::Resolving(sample) => {
                (SlotPhase::HeldForReport, Some(sample.submission_order))
            }
        };
        SlotView {
            phase,
            submission,
            stored_report: self.deferred_sample().map(|sample| sample.submission_order),
        }
    }
}

impl FrameSlot {
    pub(super) fn prepare_submitted_readbacks(
        &mut self,
        prepared: &PreparedRenderer,
        timed: bool,
        readback: bool,
        presented: bool,
    ) {
        self.timing.readback = readback;
        if let (PreparedRenderer::ThreeD(scene), FrameTarget::ThreeD(target)) =
            (prepared, &mut self.target)
        {
            target.map_culling_stats(scene);
            if timed {
                self.timing.layout = Some(target.timing_layout(scene.timing_layout(), readback));
                if let Some(metadata) = &mut self.timing.metadata {
                    metadata.capture(
                        target.untimed_pass_names(readback, presented),
                        target.skippable_pass_names(readback),
                        target.first_late_pass().cloned(),
                    );
                }
            }
        }
    }

    pub(super) fn pending_timing_batches(&self) -> impl Iterator<Item = (TimingFrame, u32)> {
        std::iter::once(&self.timing)
            .chain(
                self.deferred_timing
                    .as_ref()
                    .map(|deferred| &deferred.batch),
            )
            .filter_map(|batch| Some((batch.queries.pending_frame()?, batch.queries.capacity())))
    }

    pub(super) fn oldest_report(&self, numbered: bool) -> Option<(u64, bool)> {
        let active = if numbered {
            self.active_sample().map(|sample| sample.submission_order)
        } else {
            self.timing
                .queries
                .pending_frame()
                .map(|frame| frame.submission_order)
        };
        let deferred = self
            .deferred_sample()
            .map(|sample| (sample.submission_order, true));
        active
            .map(|order| (order, false))
            .into_iter()
            .chain(deferred)
            .min()
    }

    // Render and native completion are already known. Rotate the prepared
    // readback batches so mapping can finish independently of target reuse.
    pub(super) fn defer_timing(&mut self, sample: FrameSample) {
        if let Some(deferred) = &mut self.deferred_timing
            && deferred.sample.is_none()
        {
            self.timing
                .queries
                .swap_readback(&mut deferred.batch.queries);
            std::mem::swap(&mut self.timing.layout, &mut deferred.batch.layout);
            std::mem::swap(&mut self.timing.metadata, &mut deferred.batch.metadata);
            std::mem::swap(&mut self.timing.readback, &mut deferred.batch.readback);
            std::mem::swap(
                &mut self.timing.refused_pair,
                &mut deferred.batch.refused_pair,
            );
            std::mem::swap(
                &mut self.timing.refused_pass,
                &mut deferred.batch.refused_pass,
            );
            deferred.sample = Some(sample);
        } else {
            self.state = SlotState::Resolving(sample);
        }
    }

    // The preceding deferred report just drained. A completed render that
    // was waiting for this batch can now free its target, even if its own map
    // or an earlier submission on another slot still blocks publication.
    fn defer_waiting_report(&mut self) {
        if let Some(mut sample) = self.take_resolving() {
            sample.camera_culling = sample
                .camera_culling
                .or_else(|| self.target.take_culling_counts_if_3d());
            self.defer_timing(sample);
        }
    }

    /// A rendered timing batch needs storage that exists but is still taken.
    pub(super) fn report_storage_exhausted(&self) -> bool {
        self.timing.queries.pending_frame().is_some()
            && self.deferred_timing.is_some()
            && !self.report_storage_free()
    }

    /// Count a completed render's optional report unavailable without resolving
    /// it, so the target can be reused. `None` until its render callback has run.
    pub(super) fn refuse_report_capacity(
        &mut self,
        sample: &mut FrameSample,
        generation: u64,
        stats: &mut TimingStats,
        device: &wgpu::Device,
    ) -> Option<TimingRefusal> {
        match self.timing.queries.abandon_rendered(generation) {
            Ok(false) => None,
            Ok(true) => {
                self.timing
                    .reject_sample(sample, stats, TimingRefusal::ReportCapacity);
                Some(TimingRefusal::ReportCapacity)
            }
            Err(error) => {
                let reason = self.timing.refuse_timing(sample, stats, error);
                self.timing.queries.recover_readback(device);
                Some(reason)
            }
        }
    }

    /// Independent report storage exists and holds no report.
    pub(super) fn report_storage_free(&self) -> bool {
        self.deferred_timing
            .as_ref()
            .is_some_and(|deferred| deferred.sample.is_none())
    }

    /// Reports this slot stores apart from its target or holds with it.
    pub(super) fn stored_reports(&self) -> usize {
        usize::from(self.deferred_sample().is_some())
            + usize::from(matches!(self.state, SlotState::Resolving(_)))
    }

    pub(super) fn deferred_sample(&self) -> Option<&FrameSample> {
        self.deferred_timing.as_ref()?.sample.as_ref()
    }

    pub(super) fn active_sample(&self) -> Option<&FrameSample> {
        match &self.state {
            SlotState::Rendering(sample) | SlotState::Resolving(sample) => Some(sample),
            SlotState::Free => None,
        }
    }

    pub(super) fn samples(&self) -> impl Iterator<Item = &FrameSample> {
        self.active_sample()
            .into_iter()
            .chain(self.deferred_sample())
    }

    pub(super) fn is_pending(&self) -> bool {
        self.active_sample().is_some() || self.deferred_sample().is_some()
    }

    pub(super) fn discard_timing(
        &mut self,
        generation: u64,
        stats: &mut TimingStats,
    ) -> Result<(), TimingError> {
        if self.timing.queries.discard_recorded(generation)? {
            stats.gathered += 1;
            stats.refuse(TimingRefusal::Discarded);
        }
        Ok(())
    }
}

// Target reuse or a surface rebind can change the graph before timing resolves.
// Retain the submitted graph's metadata using prepared storage and shared names.
struct FrameTimingMetadata {
    unmeasured: Vec<Arc<str>>,
    skippable: Vec<Arc<str>>,
    first_late_pass: Option<Arc<str>>,
}

impl FrameTimingMetadata {
    fn new(graph_passes: usize) -> Self {
        Self {
            unmeasured: Vec::with_capacity(graph_passes),
            skippable: Vec::with_capacity(graph_passes),
            first_late_pass: None,
        }
    }

    fn capture(
        &mut self,
        unmeasured: impl Iterator<Item = Arc<str>>,
        skippable: impl Iterator<Item = Arc<str>>,
        first_late_pass: Option<Arc<str>>,
    ) {
        self.unmeasured.clear();
        self.unmeasured.extend(unmeasured);
        self.skippable.clear();
        self.skippable.extend(skippable);
        self.first_late_pass = first_late_pass;
    }
}

impl FrameTimingBatch {
    #[expect(
        clippy::too_many_arguments,
        reason = "publication uses the slot metadata and host counter history"
    )]
    fn collect_or_refuse(
        &mut self,
        device: &wgpu::Device,
        generation: u64,
        target: &FrameTarget,
        records: &mut TimingRecords,
        sample: &mut FrameSample,
        stats: &mut TimingStats,
        counters: (&mut FrameCounters, &mut [[u64; 2]]),
    ) -> bool {
        match self.collect_timing(generation, target, records, sample, stats, counters) {
            Ok(ready) => ready,
            Err(error) => {
                self.refuse_timing(sample, stats, error);
                if !matches!(error, TimingError::InvalidTimestamp { .. }) {
                    self.queries.recover_readback(device);
                }
                true
            }
        }
    }

    fn refuse_timing(
        &mut self,
        sample: &mut FrameSample,
        stats: &mut TimingStats,
        error: TimingError,
    ) -> TimingRefusal {
        let reason = match error {
            TimingError::InvalidTimestamp { reason, start, end } => {
                self.refused_pair = Some([start, end, 0]);
                self.refused_pass = self.queries.take_refused_pass();
                reason
            }
            TimingError::StaleGeneration => TimingRefusal::RetiredDevice,
            _ => TimingRefusal::Readback,
        };
        self.reject_sample(sample, stats, reason);
        reason
    }

    fn reject_sample(
        &mut self,
        sample: &mut FrameSample,
        stats: &mut TimingStats,
        reason: TimingRefusal,
    ) {
        self.queries.clear_frame();
        stats.refuse(reason);
        sample.timing_fault = true;
    }

    fn collect_timing(
        &mut self,
        generation: u64,
        target: &FrameTarget,
        records: &mut TimingRecords,
        sample: &mut FrameSample,
        stats: &mut TimingStats,
        (frame_counters, resolved): (&mut FrameCounters, &mut [[u64; 2]]),
    ) -> Result<bool, TimingError> {
        let frame = self.queries.pending_frame();
        if self
            .queries
            .collect_in_submission_order(
                generation,
                frame_counters,
                resolved,
                sample.submission_order,
            )?
            .is_none()
        {
            return Ok(false);
        }
        let (passes, cleared) = self.queries.collected().expect("collected a timed batch");
        let presented = sample.surface_presented;
        let durations = match target {
            FrameTarget::ThreeD(_) => self
                .layout
                .and_then(|layout| validate_pass_timings(passes, cleared, presented, layout)),
            FrameTarget::TwoD(target) => cleared
                .is_empty()
                .then(|| validate_sprite_timings(passes, presented, target.is_float()))
                .flatten(),
        };
        let Some((present, contribution)) = durations else {
            self.reject_sample(sample, stats, TimingRefusal::Layout);
            return Ok(true);
        };
        if frame
            != Some(TimingFrame {
                device_generation: generation,
                submission_order: sample.submission_order,
            })
        {
            self.reject_sample(sample, stats, TimingRefusal::Layout);
            return Ok(true);
        }
        let timing = records.publish(|record| match (target, self.metadata.as_mut()) {
            (_, Some(metadata)) => {
                let boundary = metadata
                    .first_late_pass
                    .as_deref()
                    .and_then(|name| self.queries.effect_boundary(name));
                self.queries.move_frame_results(record);
                record.skippable_passes(metadata.skippable.drain(..));
                record.set_effect_boundary(boundary);
                record.unmeasured(metadata.unmeasured.drain(..));
            }
            (FrameTarget::ThreeD(target), None) => {
                let boundary = target
                    .first_late_pass()
                    .and_then(|name| self.queries.effect_boundary(name));
                self.queries.move_frame_results(record);
                record.skippable_passes(target.skippable_pass_names(self.readback));
                record.set_effect_boundary(boundary);
                record.unmeasured(target.untimed_pass_names(self.readback, presented));
            }
            (FrameTarget::TwoD(target), None) => {
                self.queries.move_frame_results(record);
                target.timing_metadata(record, self.readback, presented);
            }
        });
        if let Some(timing) = timing {
            stats.published += 1;
            sample.gpu_pass_ns = Some(timing);
            sample.gpu_present_ns = present;
            sample.gpu_contribution_ns = contribution;
        } else {
            self.reject_sample(sample, stats, TimingRefusal::ReportsHeld);
        }
        Ok(true)
    }
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod probes {
    use super::*;

    impl FrameSlot {
        pub(in crate::runtime) fn completion_gate(&self) -> Arc<AtomicBool> {
            Arc::clone(&self.render_done)
        }

        pub(in crate::runtime) fn replace_completion_gate(&mut self, gate: Arc<AtomicBool>) {
            self.render_done = gate;
        }

        pub(in crate::runtime) fn take_test_submission(&mut self) -> FrameSample {
            self.take_rendering()
                .expect("the frame must have submitted")
        }

        pub(in crate::runtime) fn timing_layout(&self) -> Option<SceneTimingLayout> {
            self.timing.layout
        }

        #[cfg(target_os = "macos")]
        pub(in crate::runtime) fn deferred_queries(&mut self) -> &mut GpuTimings {
            &mut self
                .deferred_timing
                .as_mut()
                .expect("deferred timing")
                .batch
                .queries
        }
    }
}
