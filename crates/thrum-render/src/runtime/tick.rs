//! View-independent tick submission on the frame host's queue.

use super::submission::{SubmissionLease, TickSubmissionStats};
use super::{FrameError, FrameWorld, IN_FLIGHT, RenderWorld, SceneSource};
use crate::timing::{GpuTimings, TimingCategory};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Install the shell's submission permission. It survives device replacement.
    pub fn set_submission_lease(&mut self, permission: Box<dyn SubmissionLease>) {
        self.gate.install(permission);
    }

    /// Maximum tick submissions in flight on this host, independent of view slots.
    pub const MAX_TICK_SUBMISSIONS: usize = IN_FLIGHT;

    /// View-independent submission counts.
    pub const fn tick_submission_stats(&self) -> TickSubmissionStats {
        self.ticks.stats()
    }

    /// Ask for posted tick work before waiting for optional rendering.
    /// This performs no clock observation, publication read or device poll.
    ///
    /// # Errors
    /// Returns a device fault if the active generation cannot submit.
    pub fn ask_tick_stage(&mut self) -> Result<(), FrameError> {
        self.submit_tick_work(false)
    }

    pub(super) fn ask_tick_stage_for_view(&mut self) -> Result<(), FrameError> {
        self.submit_tick_work(self.timing_requested)
    }

    fn submit_tick_work(&mut self, time_with_view: bool) -> Result<(), FrameError> {
        let Some(scene) = self.prepared.three_d() else {
            return Ok(());
        };
        let passes = &scene.effect_graph().tick_passes;
        if passes.is_empty() {
            return Ok(());
        }
        let Some(contribution) = &self.contribution else {
            return Ok(());
        };
        let active: Vec<_> = (0..passes.len())
            .filter(|&index| contribution.tick_has_work(index))
            .collect();
        if active.is_empty() {
            return Ok(());
        }
        if !self.ticks.admit(Self::MAX_TICK_SUBMISSIONS) {
            return Ok(());
        }
        self.check_native_completion()?;
        let scene = self.prepared.require_3d()?;
        let passes = &scene.effect_graph().tick_passes;
        let tick_duration = self.world.tick_duration();
        // Reserve alongside the next admitted view's queries without claiming its slot.
        // Tick work still runs when the optional view is backpressured.
        let timing_slot = if time_with_view {
            self.admissible_slot()
        } else {
            None
        };
        let contribution = self.contribution.as_deref_mut().expect("tick contribution");
        let mut recording = Some((
            contribution,
            timing_slot.map(|index| self.active.slots[index].queries_mut()),
        ));
        let mut submitted = false;
        let mut error = None;
        let mut record = |confirm: &dyn Fn() -> bool| {
            let Some((contribution, timing)) = recording.take() else {
                return;
            };
            match record_tick_passes(
                &self.device,
                contribution,
                passes,
                &active,
                timing,
                self.generation,
                tick_duration,
            ) {
                Ok(encoder) => {
                    submitted = confirm() && self.gate.send(&self.queue, [encoder]).is_some();
                }
                Err(fault) => error = Some(fault),
            }
        };
        self.gate.with_entry(&mut record);
        self.ticks.bind_timing(timing_slot);
        if !submitted {
            self.discard_tick_timing_without_view();
            if let Some(error) = error {
                return Err(error);
            }
            self.ticks.refuse_permission();
            return Ok(());
        }
        self.ticks.submitted(&self.queue);
        self.contribution
            .as_deref_mut()
            .expect("submitted tick contribution")
            .tick_submitted(&active);
        Ok(())
    }

    pub(super) fn discard_tick_timing_without_view(&mut self) {
        if let Some(index) = self.ticks.take_timing()
            && let Some(slot) = self.active.slots.get_mut(index)
            && slot.is_free()
        {
            let _ = slot.queries_mut().discard_unsubmitted(self.generation);
        }
    }
}

fn record_tick_passes(
    device: &wgpu::Device,
    contribution: &mut dyn crate::contribution::FeatureEntry,
    passes: &[crate::contribution::TickPass],
    active: &[usize],
    mut timing: Option<&mut GpuTimings>,
    generation: u64,
    tick_duration: std::time::Duration,
) -> Result<wgpu::CommandBuffer, FrameError> {
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some(super::PICTURE_ENCODERS[1]),
    });
    for &index in active {
        let name = &passes[index].name;
        contribution.encode_tick_upload(index, &mut encoder, tick_duration);
        let timestamp_writes = timing
            .as_deref_mut()
            .map(|queries| queries.compute_writes(generation, name, TimingCategory::Effects))
            .transpose()
            .map_err(|error| FrameError::gpu("tick timestamps", error))?
            .flatten();
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some(name),
                timestamp_writes,
            });
            contribution.encode_tick(index, &mut pass);
        }
        contribution.encode_tick_readback(index, &mut encoder);
    }
    Ok(encoder.finish())
}

#[cfg(all(test, not(target_arch = "wasm32")))]
mod tests;
