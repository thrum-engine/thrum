//! The frame owner schedules detached builds and chooses the publication barrier.

use super::{
    CreationPhase, FrameError, FrameWorld, PreparedVisual, RenderWorld, SceneSource,
    VisualPrepareInputs,
};
use std::sync::Arc;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Copy presentation inputs once for an asynchronous visual preparation.
    /// This copies the finite scene only on accepted edits, never on ticks.
    pub fn visual_prepare_inputs(&self) -> VisualPrepareInputs {
        VisualPrepareInputs::retain(
            &self.prepared,
            self.scene.recipe(),
            &self.queue,
            self.interface_inputs(),
            self.destination(),
            self.active.render_extent,
            &self.visual_owner,
            self.creations.detach(),
            self.refuses_rays(),
        )
    }

    /// Select a fully prepared cooked view at a GPU-safe extraction barrier.
    /// `false` retains the candidate for retry while older packets are live.
    ///
    /// # Errors
    ///
    /// Returns a binding, upload or failed Maps retry without replacing the active view.
    ///
    pub fn publish_visual(&mut self, candidate: &mut PreparedVisual) -> Result<bool, FrameError> {
        candidate.validate_owner(&self.visual_owner)?;
        self.poll_gpu()?;
        if self.pending_frames() != 0 {
            return Ok(false);
        }
        let creations = self.creations.clone();
        let _region = creations.region(CreationPhase::Transition, "publish-visual");
        let mut accepted = candidate.request(self.active.render_extent)?;
        let queue = self.queue.clone();
        let frame = self.source.scene_view(
            self.world.source(),
            self.presentation_alpha(),
            accepted.extent,
            Some(accepted.lighting),
        )?;
        let presenter = self.presenter.take();
        let publication = if accepted.needs_staging() {
            accepted.stage(
                presenter.as_ref(),
                &queue,
                &frame,
                |selection, detached, inputs| {
                    self.stage_attached_3d_transition(selection, Some(detached), inputs)
                },
            )
        } else {
            accepted.refresh(presenter.as_ref(), |scene| {
                let (view, inherit_rows) = self
                    .refresh_replacement(scene, &queue, &frame)?
                    .into_parts();
                if inherit_rows {
                    scene
                        .prepared
                        .require_3d_mut()?
                        .commit_mesh_rows(self.prepared.require_3d_mut()?);
                }
                Ok(view)
            })
        };
        self.presenter = presenter;
        let contribution_prepared = self.install_scene_publication(publication?);
        let generation = accepted.finish();
        self.scene.install_lighting(generation.lighting);
        self.visual_revision = generation.revision;
        if let Some((extent, presenter)) = generation.extent {
            self.active.render_extent = extent;
            if self
                .surface_output_policy
                .is_some_and(|output| output.output_extent != presenter.extent())
            {
                self.surface_output_policy = None;
            }
            self.presenter = Some(presenter);
            self.presenter_generation += 1;
        }
        self.reset_replacement_history();
        self.visual_owner = Arc::new(());
        if !contribution_prepared {
            self.rebuild_contribution(crate::features::surface::Rebuild::Replacement);
        }
        Ok(true)
    }
}
