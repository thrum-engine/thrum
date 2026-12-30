//! Drain outstanding submissions before a contribution changes its layout.
//! The caller owns the current scene and decides when the replacement can draw.

use super::{FrameError, FrameWorld, RenderWorld, SceneSource};
use crate::{features::surface::Rebuild, runtime_host::receiver::Repreparation};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Re-prepare the attached scene contribution in place, along the path a visual
    /// republication takes, for a change of what it declares, such as a quality preset.
    /// Reconstruction history is reset. A contribution without one is left as it is.
    /// It replaces the frame slots, so it runs only with no submitted frame pending.
    ///
    /// # Errors
    /// Refuses while submitted frames await completion, leaving everything as it was. Reports
    /// why the contribution refused re-preparation; it is then detached, as after any failed
    /// rebuild, and the base scene remains usable.
    pub fn reprepare_scene_contribution(&mut self) -> Result<(), FrameError> {
        #[cfg(all(target_arch = "wasm32", not(thrum_flat)))]
        if self.receiver.waiting(&self.visual_owner) {
            if let Some(candidate) = self.receiver.poll()? {
                self.install_receiver(candidate)?;
                self.restore_contribution(Rebuild::Replacement)?;
            }
            return Ok(());
        }
        if self.contribution.is_none() {
            return Ok(());
        }
        if self.pending_frames() != 0 {
            return Err(FrameError::InvalidState(
                "re-preparation waits for submitted frames to complete",
            ));
        }
        // Staging can replace or detach a feature even when all passes and
        // target formats stay the same. Invalidate its detached work before
        // mutation and bind each parked camera to the new member on next use.
        if self.panes.is_some() || self.monitors.is_some() {
            self.discard_parked_views();
        }
        if let Some(contribution) = &mut self.contribution {
            self.receiver.stage(
                &mut self.visual_owner,
                self.scene.recipe().sun_path,
                |slot| {
                    contribution.stage_reprepare(slot);
                },
            );
        }
        #[cfg(not(thrum_flat))]
        if self.receiver.needs_build() && self.prepared.three_d().is_some() {
            let lighting = self.replacement_frame(self.active.render_extent)?.lighting;
            if let Some(candidate) =
                self.receiver
                    .prepare(&self.prepared, self.scene.recipe(), &self.queue, lighting)?
            {
                self.install_receiver(candidate)?;
                return self.restore_contribution(Rebuild::Replacement);
            }
            self.repreparation = Repreparation::Draining;
            return Ok(());
        }
        self.restore_contribution(Rebuild::InPlace)
    }

    #[cfg(not(thrum_flat))]
    fn install_receiver(
        &mut self,
        candidate: crate::runtime_host::receiver::Receiver,
    ) -> Result<(), FrameError> {
        let (next, provider) = self
            .receiver
            .commit(candidate, &mut self.prepared, &self.queue)?;
        self.install_prepared_for_display(next);
        self.scene.install_receiver(provider);
        Ok(())
    }

    fn restore_contribution(&mut self, rebuild: Rebuild) -> Result<(), FrameError> {
        self.contribution_error = None;
        self.rebuild_contribution(rebuild);
        self.repreparation = Repreparation::Restoring;
        self.reset_replacement_history();
        if let Some(governor) = &mut self.governor {
            governor.refresh();
        }
        match &self.contribution_error {
            Some(error) => Err(FrameError::Scene(error.clone())),
            None => Ok(()),
        }
    }

    // Decide once per world advance, before either serial path reserves a slot.
    // Tick work continues while submitted views drain or materials validate.
    pub(super) fn advance_repreparation(&mut self) -> Result<(), FrameError> {
        if self
            .contribution
            .as_ref()
            .is_some_and(|entry| entry.wants_reprepare())
        {
            self.repreparation = Repreparation::Draining;
        }
        if self.repreparation == Repreparation::Draining && self.pending_frames() == 0 {
            self.reprepare_scene_contribution()?;
        }
        if self.repreparation == Repreparation::Restoring && self.contribution_restored() {
            self.repreparation = Repreparation::Ready;
        }
        Ok(())
    }

    /// Whether the scene's contribution has back all that a preparation makes again beside the
    /// frames, such as a material that a thread compiles. Until then frames draw a stand-in for it.
    pub fn contribution_restored(&mut self) -> bool {
        self.contribution
            .as_mut()
            .is_none_or(|entry| entry.reprepare_ready())
    }
}
