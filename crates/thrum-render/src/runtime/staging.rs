//! Scene changes on a live device. Prepare the replacement privately. Keep the
//! shell's submission permission, timing sequence, outstanding captures and world
//! until the caller can transfer the game in one infallible step.

use super::{DevicePrepareInputs, FrameError, FrameSlot, FrameWorld, RenderWorld, SceneSource};
use crate::{
    capabilities::DeviceContext,
    resources::presentation::{SurfacePresenter, SurfaceProfile},
};

/// Predicted extra allocation. A shell can impose a smaller allowance than the
/// platform currently reports, e.g. when another window has reserved memory.
#[derive(Clone, Copy, Debug)]
pub struct SceneBudget {
    /// Fresh GPU bytes, before releasing any live resources.
    pub estimated: u64,
    /// Optional upper bound on the headroom available to this window.
    pub allowance: Option<u64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Placement {
    Alongside,
    Park,
    Refuse,
}

impl SceneBudget {
    fn placement(self, headroom: u64, transient: u64) -> Placement {
        let available = self.allowance.map_or(headroom, |limit| limit.min(headroom));
        if self.estimated <= available {
            Placement::Alongside
        } else if self.estimated <= available.saturating_add(transient) {
            Placement::Park
        } else {
            Placement::Refuse
        }
    }
}

/// A candidate uses the existing device, queue and physical surface policy.
/// It cannot acquire or present the live surface.
pub struct SceneDevice<'a> {
    /// Live device generation and shared immutable resources.
    pub capabilities: &'a DeviceContext,
    /// Device that owns the window's GPU objects.
    pub device: &'a wgpu::Device,
    /// Queue ordered with the previous scene.
    pub queue: &'a wgpu::Queue,
    /// Current surface profile, if the host presents to a surface.
    pub surface: Option<SurfaceProfile>,
}

struct Transition<'a, W: FrameWorld, V: SceneSource<W::Page>> {
    world: &'a mut RenderWorld<W, V>,
    parked: Option<DevicePrepareInputs>,
}

impl<W: FrameWorld, V: SceneSource<W::Page>> Transition<'_, W, V> {
    fn restore(&mut self) -> Result<(), FrameError> {
        if let Some(inputs) = &self.parked {
            inputs.restore_targets(self.world)?;
            self.parked = None;
        }
        Ok(())
    }
}

impl<W: FrameWorld, V: SceneSource<W::Page>> Drop for Transition<'_, W, V> {
    fn drop(&mut self) {
        // A cancelled async build has no result through which to report an error.
        // Return the previous scene's slot arena even on that path.
        drop(self.restore());
    }
}

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Size a scene for the actual output, before any render-scale reduction.
    #[must_use]
    pub fn scene_extent(&self) -> [u32; 2] {
        self.presenter
            .as_ref()
            .map_or(self.active.render_extent, SurfacePresenter::extent)
    }

    /// Build a complete scene using the same path as first launch. The live
    /// source and world are read-only during preparation. Only publication may
    /// transfer the running session, and no fallible operation follows it.
    ///
    /// # Errors
    /// Refuses a tight budget, a withdrawn lease or an incompatible candidate.
    /// On preparation failure restore any parked targets before returning.
    pub async fn reassemble<E: From<FrameError>>(
        &mut self,
        budget: SceneBudget,
        prepare: impl AsyncFnOnce(SceneDevice<'_>, &W, &V) -> Result<Self, E>,
        transfer: impl FnOnce(&mut W, &mut V, &mut W, &mut V),
    ) -> Result<(), E> {
        self.require_ready()?;
        if !self.gate.permitted() {
            return Err(FrameError::InvalidState("scene lost submission permission").into());
        }
        let held = self
            .memory()
            .iter()
            .map(crate::memory::MemoryHeld::bytes)
            .sum();
        let transient = self.target_tally(true).finish("releasable", None).bytes();
        let headroom = self.device_capabilities().scene_headroom(held);
        let parked = match budget.placement(headroom, transient) {
            Placement::Alongside => None,
            Placement::Refuse => {
                return Err(
                    FrameError::InvalidState("scene exceeds the available device memory").into(),
                );
            }
            Placement::Park => {
                if self.pending_frames() != 0 || self.making_up.in_flight_presents() != 0 {
                    return Err(FrameError::InvalidState(
                        "scene needs its outstanding frames to finish before parking targets",
                    )
                    .into());
                }
                let inputs = self.device_prepare_inputs()?;
                self.active.slots.clear();
                self.active.retired_slots.clear();
                self.discard_split();
                self.making_up.discard();
                Some(inputs)
            }
        };
        let mut turn = Transition {
            world: self,
            parked,
        };
        let running = &*turn.world;
        let device = SceneDevice {
            capabilities: running.device_capabilities(),
            device: &running.device,
            queue: &running.queue,
            surface: running.presenter.as_ref().map(SurfacePresenter::profile),
        };
        // Native entry points also allocate during feature attachment, after
        // the renderer's own pipeline scope. Catch those errors before handoff.
        #[cfg(not(target_arch = "wasm32"))]
        let scopes = [
            wgpu::ErrorFilter::Internal,
            wgpu::ErrorFilter::OutOfMemory,
            wgpu::ErrorFilter::Validation,
        ]
        .map(|filter| running.device.push_error_scope(filter));
        let candidate = prepare(device, &running.world, &running.source)
            .await
            .and_then(|mut prepared| {
                if prepared.source.local_views() > 1 {
                    prepared.prepare_grid()?;
                }
                Ok(prepared)
            });
        #[cfg(not(target_arch = "wasm32"))]
        {
            let [internal, memory, validation] = scopes;
            let [validation, memory, internal] =
                [validation, memory, internal].map(wgpu::ErrorScopeGuard::pop);
            if let Some(error) = validation.await.or(memory.await).or(internal.await) {
                drop(candidate);
                turn.restore()?;
                return Err(FrameError::gpu("assembling the replacement scene", error).into());
            }
        }
        let mut next = match candidate {
            Ok(next) => next,
            Err(error) => {
                turn.restore()?;
                return Err(error);
            }
        };
        if let Err(error) = turn.world.check_candidate(&next) {
            drop(next);
            turn.restore()?;
            return Err(error.into());
        }
        let current = &mut *turn.world;
        transfer(
            &mut current.world,
            &mut current.source,
            &mut next.world,
            &mut next.source,
        );
        turn.parked = None;
        turn.world.commit_scene(next);
        Ok(())
    }

    fn check_candidate(&self, next: &Self) -> Result<(), FrameError> {
        next.require_ready()?;
        if !self.gate.permitted()
            || self.device_capabilities().key() != next.device_capabilities().key()
            || self.scene_kind() != next.scene_kind()
            || self.presenter.as_ref().map(SurfacePresenter::profile)
                != next.presenter.as_ref().map(SurfacePresenter::profile)
            || next.pending_frames() != 0
            || next.contribution_error.is_some()
        {
            return Err(FrameError::InvalidState(
                "the prepared scene no longer matches this device and its surface",
            ));
        }
        Ok(())
    }

    fn commit_scene(&mut self, mut next: Self) {
        // Existing queue serials, frame timings and capture ownership survive the
        // change. An outstanding pick retains its own immutable lookup table.
        next.active
            .retired_slots
            .append(&mut self.active.retired_slots);
        next.active
            .retired_slots
            .extend(self.active.slots.drain(..).filter(FrameSlot::is_pending));
        std::mem::swap(&mut self.active.pick, &mut next.active.pick);
        self.install_prepared_for_display(next.prepared);
        self.active = next.active;
        self.panes = next.panes;
        self.monitors = next.monitors;
        self.presenter = next.presenter;
        self.presenter_generation += 1;
        self.surface_output_policy = next.surface_output_policy;
        self.making_up.discard();
        self.scene = next.scene;
        self.source = next.source;
        self.extractor = next.extractor;
        self.last_extracted = next.last_extracted;
        self.last_scene_apply = next.last_scene_apply;
        self.changed_slots = next.changed_slots;
        self.governor = next.governor;
        self.governor_display_tick = None;
        self.visual_owner = next.visual_owner;
        self.visual_lighting = next.visual_lighting;
        self.visual_revision = next.visual_revision;
        self.contribution = next.contribution;
        self.contribution_error = None;
        self.ray_refusal = next.ray_refusal;
        #[cfg(target_arch = "wasm32")]
        {
            self.pending_receiver = None;
        }
        self.repreparation = next.repreparation;
        #[cfg(not(target_arch = "wasm32"))]
        {
            self.left_out = next.left_out;
        }
        self.reset_replacement_history();
        self.resize_drawable_capture();
    }
}

#[cfg(test)]
mod tests {
    use super::{Placement, SceneBudget};

    #[test]
    fn only_releasable_memory_can_cover_the_shortfall() {
        let budget = SceneBudget {
            estimated: 120,
            allowance: None,
        };
        assert_eq!(budget.placement(120, 0), Placement::Alongside);
        assert_eq!(budget.placement(100, 20), Placement::Park);
        assert_eq!(budget.placement(100, 19), Placement::Refuse);
        let limited = SceneBudget {
            estimated: 120,
            allowance: Some(90),
        };
        assert_eq!(limited.placement(500, 20), Placement::Refuse);
    }
}
