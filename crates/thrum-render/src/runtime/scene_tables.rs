//! The first eye applies a publication. Each eye then samples its own
//! dressed rows and material table into the shared draw buffers.

use super::{FrameError, FrameWorld, RenderWorld, SceneSource, SourceTick};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Give each changed row its mesh before the Sun's view is fitted to it.
    pub(super) fn follow_meshes(&mut self) {
        if let Some(prepared) = self.prepared.three_d_mut() {
            prepared.follow_meshes(&self.scene.instances, &self.changed_slots);
        }
    }

    /// Take this picture's materials and the rows it places itself, and return
    /// how many the scene refused.
    pub(super) fn sample_scene_tables(
        &mut self,
        source: SourceTick,
        alpha: f32,
    ) -> Result<usize, FrameError> {
        let refused = self.prepared.three_d_mut().map_or(Ok(0), |prepared| {
            prepared
                .upload_materials(
                    &self.queue,
                    &mut self.scene.materials,
                    self.upload_reset_pending,
                    |rows| self.source.sample_material_rows(source, alpha, rows),
                )
                .map_err(|error| FrameError::gpu("material update", error))
        })?;
        if let Some(prepared) = self.prepared.three_d_mut() {
            prepared.follow_laid(&self.queue);
        }
        let sampler = &self.source;
        let dropped = self.scene.apply_picture_rows(
            self.extractor.frame(),
            &mut self.changed_slots,
            |rows| sampler.sample_rows(source, alpha, rows),
        );
        Ok(refused + dropped)
    }

    pub(super) fn restore_upload_slots(&mut self) -> Result<(), FrameError> {
        if self.upload_reset_pending {
            self.changed_slots.clear();
            let count = u32::try_from(self.scene.instances.len())
                .map_err(|_| FrameError::InvalidState("scene instance slots exceed u32"))?;
            self.changed_slots.extend(0..count);
        }
        Ok(())
    }

    pub(super) fn retry_upload(&mut self) {
        self.upload_reset_pending = true;
        self.request_history_reset(true);
        self.active.last_view_source = None;
    }
}
