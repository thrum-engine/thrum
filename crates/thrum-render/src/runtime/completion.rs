//! GPU completion polling: completed renders release their frame slots, and
//! their optional reports move to report storage or publish in submission order.

use super::{FrameError, FrameSlot, FrameWorld, RenderWorld, SceneSource};
use crate::runtime_host::admission_trace;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    pub(super) fn poll_gpu(&mut self) -> Result<(), FrameError> {
        #[cfg(target_os = "macos")]
        let before = self.slot_poll_start();
        self.check_native_completion()?;
        self.device
            .poll(wgpu::PollType::Poll)
            .map_err(|error| FrameError::gpu("GPU poll", error))?;
        // Inspect every completed native segment before resolving any slot's
        // queries: a later failed slot must also forbid earlier readback work.
        self.check_native_completion()?;
        if !self.gate.resume(&self.queue) {
            return Ok(());
        }
        self.collect_frame_timings();
        let numbered = self.numbered_frame_timing;
        // A browser target is released once its render completes; its optional
        // report moves to the slot's independent storage, or is counted
        // unavailable when that storage still holds an earlier report.
        let release = self.admission.release_targets_before_reports
            && !numbered
            && self.display_history.unnumbered();
        let can_defer =
            numbered || release || (self.governor.is_some() && self.display_history.unnumbered());
        let mut ready_refusal = false;
        let current = self.active.slots.len();
        let mut outstanding = self
            .active
            .slots
            .iter()
            .chain(&self.active.retired_slots)
            .map(FrameSlot::stored_reports)
            .sum::<usize>();
        for (index, slot) in self
            .active
            .slots
            .iter_mut()
            .chain(&mut self.active.retired_slots)
            .enumerate()
        {
            let Some(mut sample) = slot.take_completed_render() else {
                continue;
            };
            // Counts never hold the slot: take them if their mapping
            // has settled, keeping any an earlier pass took.
            let counted = sample.camera_culling.is_some();
            let taking = self.admission_trace.as_ref().map(|trace| trace.now());
            sample.camera_culling = sample
                .camera_culling
                .or_else(|| slot.target.take_culling_counts_if_3d());
            let generation = self.generation;
            let trace = &mut self.admission_trace;
            admission_trace::collected(trace, generation, &sample, counted, taking);
            let mut refusal = None;
            if release && slot.report_storage_exhausted() {
                let Some(refused) = slot.refuse_report_capacity(
                    &mut sample,
                    generation,
                    &mut self.timing_stats,
                    &self.device,
                ) else {
                    slot.begin_rendering(sample);
                    continue;
                };
                refusal = Some(refused);
                admission_trace::refused(trace, generation, &sample, outstanding);
            } else if slot.pending_frame().is_some() {
                if !self.gate.resume(&self.queue) {
                    slot.begin_rendering(sample);
                    continue;
                }
                let mut encoder = self
                    .device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
                match slot
                    .queries_mut()
                    .resolve_if_ready(generation, &mut encoder)
                {
                    Ok(true) => {
                        self.gate.resolve(&self.queue, encoder);
                        let submission = sample.submission_order;
                        let free = usize::from(slot.report_storage_free());
                        if can_defer {
                            slot.defer_timing(sample);
                        } else {
                            slot.begin_resolving(sample);
                        }
                        let held = !slot.is_free();
                        admission_trace::stored(
                            trace,
                            generation,
                            submission,
                            held,
                            [free, outstanding],
                            (!held && index < current).then_some(index),
                        );
                        outstanding += 1;
                        continue;
                    }
                    Ok(false) => {
                        slot.begin_rendering(sample);
                        continue;
                    }
                    Err(error) => {
                        refusal = Some(slot.refuse_timing(
                            &mut sample,
                            &mut self.timing_stats,
                            error,
                            &self.device,
                        ));
                    }
                }
            }
            let submission = sample.submission_order;
            if numbered {
                // Queue the outcome even if there was no timestamp batch.
                // Timing requested without a batch is unavailable, not a
                // failed batch in the timestamp ledger.
                slot.defer_timing(sample);
                ready_refusal = true;
            } else {
                if let Some(governor) = &mut self.governor {
                    let observed = governor.observe(&sample);
                    admission_trace::governor_observed(trace, generation, &sample, observed);
                }
                let supported = slot.has_queries();
                let (pair, pass) = slot.take_refusal();
                admission_trace::published(
                    trace,
                    generation,
                    &sample,
                    admission_trace::report_timing(&sample, supported, refusal),
                    (pair, pass),
                );
                self.completed.retain(sample);
            }
            if index < current && slot.is_free() {
                admission_trace::released(trace, generation, submission, index);
            }
        }
        if ready_refusal {
            // Report refusals without a batch also take the ordered path.
            if !self.gate.resume(&self.queue) {
                return Ok(());
            }
            self.collect_frame_timings();
        }
        #[cfg(target_os = "macos")]
        self.record_slot_poll(before);
        self.active.retired_slots.retain(FrameSlot::is_pending);
        self.sync_sprite_capture_stage();
        Ok(())
    }
}
