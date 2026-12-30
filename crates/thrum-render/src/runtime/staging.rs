//! Scene changes on a live device. Prepare the replacement privately. Keep the
//! shell's submission permission, timing sequence, outstanding captures and world
//! until the caller can transfer the game in one infallible step.

use super::device::ParkedLayout;
use super::{DevicePrepareInputs, FrameError, FrameSlot, FrameWorld, RenderWorld, SceneSource};
use crate::{
    capabilities::DeviceContext,
    resources::presentation::{SurfacePresenter, SurfaceProfile},
};

/// Scene resources sized before the surface owner starts preparing GPU objects.
/// The game knows the resident products and the shell knows the current extent.
#[derive(Clone, Copy, Debug)]
pub struct SceneFootprint {
    fixed: u64,
    per_pixel: u64,
}

impl SceneFootprint {
    /// Count bytes independent of the output and bytes for each output pixel.
    #[must_use]
    pub const fn new(fixed: u64, per_pixel: u64) -> Self {
        Self { fixed, per_pixel }
    }

    /// Use the whole drawable before dynamic resolution reduces the picture.
    #[must_use]
    pub fn at(self, extent: [u32; 2]) -> SceneBudget {
        let pixels = u64::from(extent[0]) * u64::from(extent[1]);
        SceneBudget {
            estimated: self
                .fixed
                .saturating_add(pixels.saturating_mul(self.per_pixel)),
            allowance: None,
        }
    }
}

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
    /// Check a cold scene. There are no previous targets to release.
    ///
    /// # Errors
    /// Refuses to start if the device or the shell has too little space.
    pub fn admit_first(self, device: &DeviceContext) -> Result<(), FrameError> {
        if self.placement(device.scene_headroom(0), 0) == Placement::Alongside {
            Ok(())
        } else {
            Err(FrameError::InvalidState(
                "scene exceeds the available device memory",
            ))
        }
    }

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

/// A pending player change belongs to the next picture. Roll back to the
/// layout whose targets were actually released, even if the request changed.
struct ParkedTargets {
    inputs: DevicePrepareInputs,
    layout: ParkedLayout,
}

struct Transition<'a, W: FrameWorld, V: SceneSource<W::Page>> {
    world: &'a mut RenderWorld<W, V>,
    parked: Option<ParkedTargets>,
}

impl<W: FrameWorld, V: SceneSource<W::Page>> Transition<'_, W, V> {
    fn restore(&mut self) -> Result<(), FrameError> {
        if let Some(parked) = &self.parked {
            parked.inputs.restore_targets(self.world, parked.layout)?;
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

/// A complete host waiting on the platform's final foreground check.
/// Dropping the proposal first releases its resources and then refits the live host.
#[must_use]
pub struct PreparedScene<'a, W: FrameWorld, V: SceneSource<W::Page>, T> {
    next: RenderWorld<W, V>,
    accompanying: T,
    turn: Transition<'a, W, V>,
}

impl<W: FrameWorld, V: SceneSource<W::Page>, T> PreparedScene<'_, W, V, T> {
    /// Publish under the current surface lease. The caller retires the old host
    /// and its outstanding capture handles outside the lease.
    pub fn install(self) -> (RenderWorld<W, V>, T) {
        let Self {
            mut next,
            accompanying,
            mut turn,
        } = self;
        next.reset_replacement_history();
        turn.parked = None;
        (std::mem::replace(turn.world, next), accompanying)
    }

    /// Withdraw the proposal before publishing any shell state.
    ///
    /// # Errors
    /// Reports an allocation failure while restoring the previous frame targets.
    pub fn cancel(self) -> Result<(), FrameError> {
        let Self {
            next,
            accompanying,
            mut turn,
        } = self;
        drop((next, accompanying));
        turn.restore()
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
        let PreparedScene {
            mut next,
            accompanying: (),
            mut turn,
        } = self
            .stage_scene::<E, ()>(budget, async move |site, world, source| {
                Ok((prepare(site, world, source).await?, ()))
            })
            .await?;
        // The existing game and controls survive this path. A whole-host
        // replacement instead brings its own world, input and controls.
        if turn.world.scene_kind() != next.scene_kind() {
            drop(next);
            turn.restore()?;
            return Err(FrameError::InvalidState(
                "the prepared scene no longer matches this device and its surface",
            )
            .into());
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

    /// Prepare a whole replacement host and its controls, retaining the running
    /// host until the surface owner either installs or cancels the proposal.
    ///
    /// # Errors
    /// Refuses outstanding packets, insufficient memory, an incompatible surface
    /// or device, a withdrawn lease or any preparation or GPU validation failure.
    pub async fn prepare_replacement<E: From<FrameError>, T>(
        &mut self,
        budget: SceneBudget,
        prepare: impl AsyncFnOnce(SceneDevice<'_>) -> Result<(Self, T), E>,
    ) -> Result<PreparedScene<'_, W, V, T>, E> {
        if self.pending_frames() != 0 || self.making_up.in_flight_presents() != 0 {
            return Err(
                FrameError::InvalidState("outstanding frames prevent host replacement").into(),
            );
        }
        self.stage_scene(budget, async move |site, _, _| prepare(site).await)
            .await
    }

    async fn stage_scene<E: From<FrameError>, T>(
        &mut self,
        budget: SceneBudget,
        prepare: impl AsyncFnOnce(SceneDevice<'_>, &W, &V) -> Result<(Self, T), E>,
    ) -> Result<PreparedScene<'_, W, V, T>, E> {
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
                let parked = ParkedTargets {
                    inputs: self.device_prepare_inputs()?,
                    layout: self.parked_layout()?,
                };
                self.active.slots.clear();
                self.active.retired_slots.clear();
                self.discard_split();
                self.making_up.discard();
                Some(parked)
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
            .and_then(|(mut prepared, accompanying)| {
                if prepared.source.local_views() > 1 {
                    prepared.prepare_grid()?;
                }
                Ok((prepared, accompanying))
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
        let (next, accompanying) = match candidate {
            Ok(next) => next,
            Err(error) => {
                turn.restore()?;
                return Err(error);
            }
        };
        if let Err(error) = turn.world.check_candidate(&next) {
            drop((next, accompanying));
            turn.restore()?;
            return Err(error.into());
        }
        Ok(PreparedScene {
            next,
            accompanying,
            turn,
        })
    }

    fn check_candidate(&self, next: &Self) -> Result<(), FrameError> {
        next.require_ready()?;
        if self.scene.recipe().root_view != next.scene.recipe().root_view {
            return Err(FrameError::InvalidState(
                "the prepared scene belongs to a different display owner",
            ));
        }
        if !self.gate.permitted()
            || self.device_capabilities().key() != next.device_capabilities().key()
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
        self.governor = next.governor;
        self.display_history.forget_tick();
        self.visual_owner = next.visual_owner;
        self.visual_revision = next.visual_revision;
        self.contribution = next.contribution;
        self.contribution_error = None;
        self.ray_refusal = next.ray_refusal;
        self.receiver = crate::runtime_host::receiver::ReceiverPreparation::default();
        self.repreparation = next.repreparation;
        self.reset_replacement_history();
        self.resize_drawable_capture();
    }
}

#[cfg(test)]
mod tests {
    use super::{Placement, SceneBudget, SceneFootprint};

    #[test]
    fn charge_the_actual_drawable_and_saturate_outsize_requests() {
        let scene = SceneFootprint::new(2048, 24);
        assert_eq!(scene.at([20, 15]).estimated, 9248);
        assert_eq!(scene.at([u32::MAX; 2]).estimated, u64::MAX);
        assert_eq!(
            SceneFootprint::new(u64::MAX, 1).at([1; 2]).estimated,
            u64::MAX
        );
    }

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
