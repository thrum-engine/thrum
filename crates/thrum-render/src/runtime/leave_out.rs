//! Publish an omission or restore the complete picture between frames.

use super::{FrameError, FrameWorld, PicturePart, RenderWorld, SceneSource};
use crate::runtime_host::picture::changes::Change;

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Draw the scene without `part` from the next frame, or whole again with `None`. The world,
    /// its clock, the camera and the scene's content stay. The scene is prepared again, as its look
    /// would ask for it, so its frame histories start over, a contribution's among them, and a
    /// picture needs its usual frames to settle.
    ///
    /// # Errors
    /// Refuses a 2D scene, pending frames and a preparation failure, which leaves the picture as it
    /// was.
    pub fn leave_out(&mut self, part: Option<PicturePart>) -> Result<(), FrameError> {
        if self.prepared.three_d().is_none() {
            return Err(FrameError::InvalidState(
                "only a 3D scene has parts to leave out",
            ));
        }
        self.require_ready()?;
        if self.pending_frames() != 0 {
            return Err(FrameError::InvalidState(
                "a part is left out between frames; let the submitted ones complete",
            ));
        }
        let change = Change::apply(&mut self.scene, self.left_out, part);
        if change.needs_preparation()
            && let Err(error) = self.prepare_without_part()
        {
            change.restore(&mut self.scene);
            return Err(error);
        }
        self.left_out = change.commit();
        Ok(())
    }

    fn prepare_without_part(&mut self) -> Result<(), FrameError> {
        let _region = self
            .creations
            .region(super::CreationPhase::Transition, "leave-out");
        let admission = crate::runtime_host::prepare::contribution_admission(
            self.scene.ray_admission(self.prepared.capabilities()),
            self.refuses_rays(),
        );
        let mut contribution = self.contribution.take();
        let prepared = self.prepare_scene_again(admission, contribution.as_deref_mut());
        self.contribution = contribution;
        prepared
    }
}
