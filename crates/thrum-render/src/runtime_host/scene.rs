//! CPU scene state shared by the eyes. Only a fresh publication replaces the
//! applied row report. Dressing and material sampling still run for every eye.
//! Failed uploads retain a full retry request until the instance write succeeds.

#[cfg(not(target_arch = "wasm32"))]
use super::picture::{
    PicturePart,
    changes::{Change, LeftOut},
};
use super::{
    input::{SceneFrame, SceneSource},
    renderer::{FrameTarget, PreparedRenderer},
};
use crate::{
    error::{RenderError, frame::FrameError},
    extract::{RenderColumns, SourceTick},
    history::ViewDiscontinuity,
    render_config::display::Reconstruction,
    render_config::scale::RenderScale,
    sun_path::SunPathProvider,
    synthetic::{
        FrameLighting, InstanceUploadReport, OffscreenTarget, PreparedSynthetic, SceneApplyReport,
        SyntheticScene, SyntheticView, mesh_rows::MeshRows,
    },
};

pub(crate) struct ReplacementInputs<'a> {
    pub(super) capabilities: crate::capabilities::DeviceContext,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) extent: [u32; 2],
    pub(super) exposure: f32,
    pub(super) destination: super::targets::Destination,
    pub(super) presenter: Option<&'a crate::resources::presentation::SurfacePresenter>,
    pub(super) region: crate::device::creation::CreationRegion,
}

impl<'a> ReplacementInputs<'a> {
    pub(crate) fn new(
        capabilities: crate::capabilities::DeviceContext,
        queue: &'a wgpu::Queue,
        extent: [u32; 2],
        exposure: f32,
        presenter: Option<&'a crate::resources::presentation::SurfacePresenter>,
        region: crate::device::creation::CreationRegion,
    ) -> Self {
        Self {
            capabilities,
            queue,
            extent,
            exposure,
            destination: presenter.into(),
            presenter,
            region,
        }
    }
}

/// Only a failed camera upload invalidates the next display's history.
/// Failure to allocate the detached target has not touched that history.
pub(crate) enum CaptureFailure {
    Target(FrameError),
    View(FrameError),
}

pub(crate) struct SceneState {
    recipe: SyntheticScene,
    last: SceneApplyReport,
    changed: Vec<u32>,
    full_upload: bool,
    lighting: Option<FrameLighting>,
    #[cfg(not(target_arch = "wasm32"))]
    left_out: Option<LeftOut>,
}

/// Only a contiguous submission from the same camera epoch may carry history.
pub(crate) struct ViewProjection {
    previous: Option<(u64, ViewDiscontinuity)>,
    output: [u32; 2],
}

impl ViewProjection {
    pub(crate) fn new(previous: Option<(u64, ViewDiscontinuity)>, output: [u32; 2]) -> Self {
        Self { previous, output }
    }

    fn apply(self, view: &SyntheticView) -> SyntheticView {
        let discontinuity = match self.previous {
            Some((epoch, pending)) if epoch == view.history_epoch() => {
                view.discontinuity().max(pending)
            }
            _ => ViewDiscontinuity::CameraCut,
        };
        view.with_discontinuity(discontinuity)
            .with_output_extent(self.output)
    }
}

/// A detached draw can inherit the active rows only once its own upload succeeds.
pub(crate) struct ReplacementView {
    view: SyntheticView,
    inherit_rows: bool,
}

impl ReplacementView {
    pub(crate) fn into_parts(self) -> (SyntheticView, bool) {
        (self.view, self.inherit_rows)
    }
}

impl SceneState {
    pub(crate) fn new(recipe: SyntheticScene) -> Self {
        Self {
            changed: Vec::with_capacity(recipe.instances.len()),
            recipe,
            last: SceneApplyReport::default(),
            full_upload: false,
            lighting: None,
            #[cfg(not(target_arch = "wasm32"))]
            left_out: None,
        }
    }

    pub(crate) fn empty() -> Self {
        Self::new(SyntheticScene::empty())
    }

    pub(crate) fn for_inspector(mut self, inspector: bool) -> Self {
        self.recipe.root_view = if inspector {
            crate::history::RenderViewId::AGENT
        } else {
            crate::history::RenderViewId::PRIMARY
        };
        self
    }

    pub(crate) fn recipe(&self) -> &SyntheticScene {
        &self.recipe
    }

    pub(crate) fn mesh_rows(&self) -> Option<MeshRows> {
        self.recipe
            .meshes
            .as_ref()
            .and_then(|selection| selection.updates.clone())
    }

    pub(crate) fn lighting(&self) -> Option<FrameLighting> {
        self.lighting
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn install_lighting(&mut self, lighting: FrameLighting) {
        self.lighting = Some(lighting);
    }

    pub(crate) fn replace(&mut self, mut scene: Self) {
        scene.lighting = self.lighting;
        #[cfg(not(target_arch = "wasm32"))]
        {
            scene.left_out = self.left_out;
        }
        scene.request_upload();
        *self = scene;
    }

    pub(crate) fn exchange_radiance(&mut self, enabled: bool) -> bool {
        std::mem::replace(&mut self.recipe.ray_hit_radiance, enabled)
    }

    pub(crate) fn install_receiver(&mut self, provider: SunPathProvider) {
        self.recipe.sun_path = Some(provider);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn omit(&mut self, part: Option<PicturePart>) -> Change {
        Change::apply(&mut self.recipe, self.left_out, part)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn restore_omission(&mut self, change: Change) {
        change.restore(&mut self.recipe);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn commit_omission(&mut self, change: Change) {
        self.left_out = change.commit();
    }

    pub(crate) fn view_for_commit(&mut self) -> &mut SyntheticView {
        &mut self.recipe.view
    }

    pub(crate) fn select_display(
        &mut self,
        projection: ViewProjection,
        frame: &SceneFrame,
        scale: RenderScale,
    ) -> Result<(), FrameError> {
        #[cfg(not(target_arch = "wasm32"))]
        let omit_bloom = self.left_out.is_some_and(LeftOut::is_bloom);
        #[cfg(target_arch = "wasm32")]
        let omit_bloom = false;
        let bare = omit_bloom
            .then(|| {
                frame
                    .view
                    .with_camera_effects(crate::capabilities::CameraEffects::default())
            })
            .transpose()?;
        let view = bare.as_ref().unwrap_or(&frame.view);
        self.recipe.view = projection.apply(view).with_render_scale(scale);
        Ok(())
    }

    pub(crate) fn select_capture(
        &mut self,
        projection: ViewProjection,
        frame: &SceneFrame,
        reconstruction: Reconstruction,
    ) -> bool {
        self.recipe.view = projection.apply(&frame.view).without_jitter();
        let cut = self.recipe.view.camera_cut();
        if reconstruction != Reconstruction::Off {
            // The detached endpoint owns no submitted temporal sample.
            self.recipe.view = self
                .recipe
                .view
                .with_reconstruction(false)
                .with_history_reset(true);
        }
        cut
    }

    pub(crate) fn capture_target(
        &self,
        prepared: &mut PreparedSynthetic,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        extent: [u32; 2],
        frame: &SceneFrame,
        alpha: f32,
    ) -> Result<OffscreenTarget, CaptureFailure> {
        let mut target = OffscreenTarget::new(device, prepared, extent[0], extent[1])
            .map_err(|error| CaptureFailure::Target(FrameError::gpu("capture target", error)))?;
        prepared
            .update_frame(queue, &mut target, &self.recipe, frame.lighting, alpha)
            .map_err(|error| CaptureFailure::View(FrameError::gpu("capture view update", error)))?;
        Ok(target)
    }

    pub(crate) fn needs_upload(&self) -> bool {
        self.full_upload
    }
    pub(crate) fn request_upload(&mut self) {
        self.full_upload = true;
    }

    pub(crate) fn sample_lights<P>(
        &mut self,
        source: &impl SceneSource<P>,
        tick: SourceTick,
        alpha: f32,
    ) {
        source.sample_local_lights(tick, alpha, &mut self.recipe.local_lights);
    }

    pub(crate) fn apply_display(
        &mut self,
        columns: &RenderColumns,
        reused: bool,
    ) -> SceneApplyReport {
        if reused {
            self.changed.clear();
        } else {
            self.last = self.apply_columns(columns);
        }
        self.last
    }

    /// An endpoint capture applies its own columns, without publishing a display report.
    pub(crate) fn apply_columns(&mut self, columns: &RenderColumns) -> SceneApplyReport {
        self.recipe.apply_render_columns(columns, &mut self.changed)
    }

    fn all_slots(&mut self) -> Result<(), FrameError> {
        self.changed.clear();
        let count = u32::try_from(self.recipe.instances.len())
            .map_err(|_| FrameError::InvalidState("scene instance slots exceed u32"))?;
        self.changed.extend(0..count);
        Ok(())
    }

    pub(crate) fn sample_picture<P>(
        &mut self,
        prepared: &mut PreparedRenderer,
        queue: &wgpu::Queue,
        sampler: &impl SceneSource<P>,
        tick: SourceTick,
        alpha: f32,
        columns: &RenderColumns,
    ) -> Result<usize, FrameError> {
        let refused = if let Some(scene) = prepared.three_d_mut() {
            let refused = scene
                .upload_materials(
                    queue,
                    &mut self.recipe.materials,
                    self.full_upload,
                    |rows| sampler.sample_material_rows(tick, alpha, rows),
                )
                .map_err(|error| FrameError::gpu("material update", error))?;
            scene.follow_laid(queue);
            refused
        } else {
            0
        };
        let dropped = self
            .recipe
            .apply_picture_rows(columns, &mut self.changed, |rows| {
                sampler.sample_rows(tick, alpha, rows);
            });
        if self.full_upload {
            self.all_slots()?;
        }
        // Fit the Sun's view only after each changed row has its mesh.
        if let Some(scene) = prepared.three_d_mut() {
            scene.follow_meshes(&self.recipe.instances, &self.changed);
        }
        Ok(refused + dropped)
    }

    pub(crate) fn upload(
        &mut self,
        prepared: &mut PreparedSynthetic,
        queue: &wgpu::Queue,
    ) -> Result<InstanceUploadReport, RenderError> {
        let report = prepared.upload_instances(queue, &self.recipe.instances, &self.changed)?;
        self.full_upload = false;
        Ok(report)
    }

    pub(crate) fn refresh_replacement(
        &mut self,
        active: &PreparedRenderer,
        replacement: &mut PreparedRenderer,
        target: &mut FrameTarget,
        queue: &wgpu::Queue,
        frame: &SceneFrame,
        authority: SourceTick,
        alpha: f32,
    ) -> Result<ReplacementView, FrameError> {
        let view = frame.view.with_history_reset(true);
        let active = active.require_3d()?;
        let prepared = replacement.require_3d_mut()?;
        let target = target.require_3d_mut()?;
        let previous = std::mem::replace(&mut self.recipe.view, view);
        prepared.inherit_submitted_view(active);
        let refreshed = (|| {
            let inherit_rows = prepared
                .stage_mesh_rows(active, queue)
                .map_err(|error| FrameError::gpu("replacement mesh rows", error))?;
            prepared.synchronize_history(queue, authority.epoch, authority.timeline);
            self.all_slots()?;
            prepared.follow_meshes(&self.recipe.instances, &self.changed);
            // Fit current view and cascades before instance packing uses caster bounds.
            prepared
                .update_frame(queue, target, &self.recipe, frame.lighting, alpha)
                .map_err(|error| FrameError::gpu("replacement frame", error))?;
            prepared
                .upload_instances(queue, &self.recipe.instances, &self.changed)
                .map_err(|error| FrameError::gpu("replacement full upload", error))?;
            Ok(ReplacementView { view, inherit_rows })
        })();
        self.recipe.view = previous;
        refreshed
    }
}

#[cfg(test)]
mod tests;
