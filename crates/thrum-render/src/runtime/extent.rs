//! Validate, configure and install a generation between completed frames.
//! The builder receives snapshots, and cannot enter the running scheduler.

use super::{
    FrameError, FrameOutput, FrameWorld, RenderWorld, SceneSource, creation::CreationPhase,
};
use crate::{resources::presentation::SurfacePresenter, runtime_host::targets};
use std::sync::Arc;
#[cfg(not(target_arch = "wasm32"))]
pub(super) mod detached;
#[cfg(not(target_arch = "wasm32"))]
use {
    self::detached::{ExtentPrepareInputs, PreparedExtent},
    super::FrameSlot,
    crate::runtime_host::prepare,
};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Resolved output policy for the installed generation.
    #[must_use]
    pub fn frame_output(&self) -> FrameOutput {
        self.surface_output_policy.unwrap_or_else(|| {
            FrameOutput::native(
                self.presenter
                    .as_ref()
                    .map_or(self.active.render_extent, SurfacePresenter::extent),
            )
        })
    }

    /// Bind the policy of a surface already installed at attach or device recovery.
    /// # Errors
    /// Refuses a request that does not match the installed surface and device.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn bind_surface_output(&mut self, request: super::ExtentRequest) -> Result<(), FrameError> {
        // An empty window has no presentable policy. Device recovery can
        // prepare a placeholder surface until the window is restored.
        if request.extent.contains(&0) {
            self.surface_output_policy = None;
            return Ok(());
        }
        if request.device != self.generation
            || !self.presenter.as_ref().is_some_and(|presenter| {
                let profile = presenter.profile();
                profile.format == request.format && profile.extent == request.output_extent()
            })
        {
            return Err(FrameError::InvalidState(
                "output policy does not match installed surface",
            ));
        }
        self.surface_output_policy = Some(request.output());
        Ok(())
    }

    /// Retain the preparation inputs for the current scene and device.
    /// # Errors
    /// Refuses a host without a presenter.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn extent_prepare_inputs(
        &self,
        extent: [u32; 2],
    ) -> Result<ExtentPrepareInputs, FrameError> {
        let presenter = self
            .presenter
            .as_ref()
            .ok_or(FrameError::InvalidState("host has no surface presenter"))?;
        self.extent_prepare_inputs_for_format(extent, presenter.profile().format)
    }

    /// Retain detached preparation inputs for a platform generation request.
    /// # Errors
    /// Refuses a host without a compatible presenter.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn extent_prepare_request(
        &self,
        request: super::ExtentRequest,
    ) -> Result<ExtentPrepareInputs, FrameError> {
        let mut inputs =
            self.extent_prepare_inputs_for_format(request.output_extent(), request.format)?;
        inputs.output = Some(request.output());
        Ok(inputs)
    }

    /// Retain detached preparation inputs for an extent and an optional EDR upgrade.
    /// # Errors
    /// Refuses a host without a compatible presenter.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn extent_prepare_inputs_for_format(
        &self,
        extent: [u32; 2],
        format: wgpu::TextureFormat,
    ) -> Result<ExtentPrepareInputs, FrameError> {
        let presenter = self
            .presenter
            .as_ref()
            .ok_or(FrameError::InvalidState("host has no surface presenter"))?;
        if format != presenter.profile().format && format != wgpu::TextureFormat::Rgba16Float {
            return Err(FrameError::InvalidState(
                "incompatible display mode transition",
            ));
        }
        let replacement = targets::ContributionResize::for_scene(
            &self.prepared,
            self.contribution.as_deref(),
            extent,
        )?;
        Ok(ExtentPrepareInputs {
            extent,
            output: None,
            format,
            device: self.device.clone(),
            queue: self.queue.clone(),
            creations: self.creations.clone(),
            targets: targets::TargetPreparation::new(&self.prepared),
            presenter: presenter.inputs(),
            owner: Arc::clone(&self.visual_owner),
            generation: self.generation,
            source: if self.scene_kind() == super::SceneKind::TwoD {
                self.sprite_capture_source_for_format(format)
            } else {
                self.active.slots[0].target.capture_source()
            },
            capture: self.captures.spec_for_generation(self.generation),
            capture_owner: self.captures.owner(),
            contribution: replacement,
        })
    }

    /// Validate a finished generation before the platform enters configure.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn admits_extent(&self, candidate: &PreparedExtent) -> bool {
        candidate.generation == self.generation
            && Arc::ptr_eq(&self.visual_owner, &candidate.owner)
            && (candidate.contribution.is_none()
                || (self.prepared.three_d().is_some() && self.contribution.is_some()))
            && self.captures.admits(candidate.capture_owner.as_ref())
    }

    /// Take a generation after the matching configure succeeds. The old
    /// ring remains alive until its submission and timestamp work is collected.
    /// Returns false for a stale device or scene preparation.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn publish_extent(&mut self, candidate: PreparedExtent) -> bool {
        self.take_extent(candidate, true)
    }

    /// Adverse control for the generation transition proof. At the same output
    /// grid, carry both the old reconstruction textures and submitted history
    /// state into the replacement generation.
    #[doc(hidden)]
    #[cfg(all(target_os = "macos", feature = "creation-counters"))]
    pub fn publish_extent_keeping_history_for_test(
        &mut self,
        mut candidate: PreparedExtent,
    ) -> bool {
        if candidate.extent != self.active.render_extent || !self.admits_extent(&candidate) {
            return false;
        }
        if let Some(prepared) = self.prepared.three_d() {
            let inputs = prepared.target_inputs();
            let Some(active) = self.active.slots[0].target.three_d() else {
                return false;
            };
            for slot in &mut candidate.slots {
                let Ok(target) = slot.target.require_3d_mut() else {
                    return false;
                };
                target.share_view_history(&inputs, active);
            }
        }
        self.take_extent(candidate, false)
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn take_extent(&mut self, candidate: PreparedExtent, reset_history: bool) -> bool {
        if !self.admits_extent(&candidate) {
            return false;
        }
        self.discard_split();
        let previous = std::mem::replace(&mut self.active.slots, candidate.slots);
        self.active
            .retired_slots
            .extend(previous.into_iter().filter(FrameSlot::is_pending));
        self.presenter = Some(candidate.presenter);
        self.surface_output_policy = candidate.output;
        if let (Some(replacement), Some(prepared), Some(contribution)) = (
            candidate.contribution,
            self.prepared.three_d_mut(),
            self.contribution.as_deref_mut(),
        ) {
            replacement.publish(prepared, contribution);
        }
        self.switch_capture_extent(candidate.capture);
        self.active.render_extent = candidate.extent;
        self.presenter_generation += 1;
        self.visual_owner = Arc::new(());
        if reset_history {
            self.reset_replacement_history();
        }
        true
    }

    /// Change the scene grid and surface together between completed frames.
    /// Zero extents and occupied slots defer with `false`. Retry with the latest
    /// extent after normal completion polling. Identical extents reuse resources.
    /// Camera policy, content, world and device remain owned by this host.
    /// # Errors
    /// Refuses an absent presenter, invalid extent or failed preparation before
    /// publishing either targets or presenter. The prior grid remains coherent.
    pub fn resize_scene_surface(&mut self, extent: [u32; 2]) -> Result<bool, FrameError> {
        self.resize_scene_surface_if(extent, || true)
    }

    /// As [`Self::resize_scene_surface`], with a platform epoch check immediately
    /// before publication. Stale preparations drop without changing the host.
    /// # Errors
    /// Returns the same preparation faults as [`Self::resize_scene_surface`].
    pub fn resize_scene_surface_if(
        &mut self,
        extent: [u32; 2],
        current: impl FnOnce() -> bool,
    ) -> Result<bool, FrameError> {
        if extent.contains(&0) {
            return Ok(false);
        }
        let presenter = self
            .presenter
            .as_ref()
            .ok_or(FrameError::InvalidState("host has no surface presenter"))?;
        if extent == self.active.render_extent && extent == presenter.extent() {
            return Ok(true);
        }
        if self.pending_frames() != 0 {
            return Ok(false);
        }
        let _region = self
            .creations
            .region(CreationPhase::Transition, "resize-scene-surface");
        #[cfg(not(target_arch = "wasm32"))]
        if self.prepared.traces()
            && let Some(scene) = self.prepared.three_d()
            && scene.secondary_view_count() != 0
        {
            let presenter = presenter
                .refit(extent, extent)
                .map_err(|error| FrameError::gpu("scene presenter resize", error))?;
            let capabilities = self.prepared.capabilities().clone();
            let queue = self.queue.clone();
            let frame = self.replacement_frame(extent, self.visual_lighting)?;
            let staged = self.stage_attached_3d_transition(
                crate::capabilities::RayStructureSelection::Enabled,
                None,
                prepare::TransitionInputs {
                    capabilities: &capabilities,
                    queue: &queue,
                    extent,
                    presenter: Some(&presenter),
                    frame: &frame,
                    exposure: scene.fallback_exposure(),
                },
            )?;
            let contribution_prepared = staged.includes_contribution();
            if !self.commit_3d_transition(staged, current) {
                return Ok(false);
            }
            self.presenter = Some(presenter);
            self.active.render_extent = extent;
            self.surface_output_policy = None;
            self.resize_drawable_capture();
            self.presenter_generation += 1;
            self.visual_owner = Arc::new(());
            self.reset_replacement_history();
            if !contribution_prepared {
                self.rebuild_contribution(crate::features::surface::Rebuild::Replacement);
            }
            return Ok(true);
        }
        let view = if self.scene_kind() == super::SceneKind::ThreeD {
            Some(
                self.source
                    .scene_view(
                        self.world.source(),
                        self.presentation_alpha(),
                        extent,
                        self.visual_lighting,
                    )?
                    .view,
            )
        } else {
            self.source
                .sprite_view(self.world.source(), self.presentation_alpha(), extent)?
                .clip_scale(extent)
                .map_err(FrameError::Render)?;
            None
        };
        let presenter = presenter
            .refit(extent, extent)
            .map_err(|error| FrameError::gpu("scene presenter resize", error))?;
        let profile = presenter.profile();
        let mut slots = if self.scene_kind() == super::SceneKind::TwoD && self.is_edr() {
            targets::prepare_capture_slots(
                &self.prepared,
                &self.queue,
                extent,
                (&presenter).into(),
                self.sprite_capture_source_for_format(profile.format),
            )?
        } else {
            targets::prepare_slots(&self.prepared, &self.queue, extent, (&presenter).into())?
        };
        targets::bind_presenter(&self.prepared, &mut slots, Some(&presenter))?;
        if !current() {
            return Ok(false);
        }
        self.discard_split();
        self.active.slots = slots;
        self.presenter = Some(presenter);
        self.active.render_extent = extent;
        self.surface_output_policy = None;
        self.resize_drawable_capture();
        if let Some(view) = view {
            self.scene.view = view;
        }
        self.presenter_generation += 1;
        self.visual_owner = Arc::new(());
        self.reset_replacement_history();
        if self
            .prepared
            .three_d()
            .is_some_and(|scene| scene.secondary_view_count() != 0)
            || self
                .contribution
                .as_ref()
                .is_some_and(|effect| effect.needs_render_capacity(extent))
        {
            self.rebuild_contribution(crate::features::surface::Rebuild::Replacement);
        }
        Ok(true)
    }
}
