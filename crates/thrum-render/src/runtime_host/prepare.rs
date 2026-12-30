//! Assemble one 2D or 3D scene, including the contribution prepared against
//! its exact layouts. The active renderer changes only at publication.

use super::{
    renderer::PreparedRenderer,
    targets::{Destination, bind_presenter, prepare_slots},
};
use crate::{
    capabilities::{DeviceContext, RayStructureSelection},
    contribution::{ContributionPasses, FeatureEntry},
    error::frame::FrameError,
    resources::presentation::{SurfacePresenter, SurfaceProfile},
    runtime::{
        slot::FrameSlot,
        together::{CompileTogether, compile_together},
    },
    sprite::{PreparedSprites, interface::SpriteInputs},
    synthetic::{FrameLighting, RetainedRayMeshes, SyntheticScene, SyntheticView},
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{contribution::ContributionCandidate, runtime_host::input::SceneFrame};
#[cfg(not(thrum_flat))]
use crate::{
    resources::readback::CaptureSource, runtime_host::targets::prepare_capture_slots, solid::Solid,
    synthetic::PreparedSynthetic,
};
#[cfg(not(target_arch = "wasm32"))]
use std::sync::Arc;

pub(crate) struct PreparedScene<R = PreparedRenderer, S = Vec<FrameSlot>> {
    pub(crate) prepared: R,
    pub(crate) slots: S,
}

/// Rebuild the contribution against the supplied scene and its exact layouts.
/// A new slot set is needed only when the graph or secondary views changed.
pub(crate) fn rebuild_3d_contribution(
    renderer: &mut PreparedRenderer,
    contribution: &mut dyn FeatureEntry,
    queue: &wgpu::Queue,
    scene: &SyntheticScene,
    extent: [u32; 2],
    presenter: Option<&SurfacePresenter>,
    rebuild: crate::features::surface::Rebuild,
) -> Result<Option<Vec<FrameSlot>>, FrameError> {
    use crate::contribution::SecondaryViewError;

    // Another contribution's casters, or this one's rebuilt, answer for none that were drawn before.
    let prepared = renderer.require_3d_mut()?;
    prepared.forget_sun_maps();
    let had_views = prepared.secondary_view_count() != 0;
    let previous_views = prepared.take_secondary();
    let previous_graph = prepared.effect_graph().clone();
    let previous_passes = prepared.contribution_passes();
    let previous_owners = prepared.contribution_owners().clone();
    let result = compile_together(|| {
        let prepared = renderer.require_3d_mut()?;
        let declarations = contribution.secondary_view_slots();
        prepared
            .prepare_secondary_views(queue, &declarations, extent, &scene.local_lights)
            .map_err(|error| match error {
                SecondaryViewError::RecordLimit
                | SecondaryViewError::LightingLimit
                | SecondaryViewError::ShaderLimit => {
                    FrameError::gpu("secondary view preparation", error)
                }
                _ => FrameError::SecondaryView(error),
            })?;
        let mut surface = prepared.scene_surface_with_views(
            queue,
            contribution.secondary_views_enabled(),
            extent,
        );
        surface.rebuild = rebuild;
        let attaching = rebuild == crate::features::surface::Rebuild::Attachment;
        if attaching {
            contribution.rebuild_for_attachment(&surface)?;
        } else {
            contribution.rebuild(&surface)?;
        }
        let graph = contribution.effect_graph();
        graph.validate().map_err(FrameError::EffectGraph)?;
        graph
            .validate_draw_targets(prepared.capabilities(), |index| {
                contribution.effect_draw_target(index)
            })
            .map_err(FrameError::EffectGraph)?;
        prepared
            .set_contribution_owners(crate::timing::ContributionOwners::of(contribution, &graph));
        let mut passes = contribution.passes();
        passes.upload |= prepared.secondary_view_count() != 0;
        if !attaching
            && graph == previous_graph
            && passes == previous_passes
            && !had_views
            && prepared.secondary_view_count() == 0
        {
            return Ok(None);
        }
        prepared.set_effect_graph(graph);
        prepared.set_contribution_passes(passes);
        let mut slots = prepare_slots(renderer, queue, extent, presenter.into())?;
        bind_presenter(renderer, &mut slots, presenter)?;
        Ok(Some(slots))
    });
    if result.is_err() {
        let prepared = renderer.require_3d_mut()?;
        prepared.set_contribution_owners(previous_owners);
        prepared.set_effect_graph(previous_graph);
        prepared.set_contribution_passes(previous_passes);
        prepared.restore_secondary(previous_views);
    }
    result
}

impl PreparedScene {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn stage_contribution(
        &mut self,
        contribution: &dyn FeatureEntry,
        queue: &wgpu::Queue,
        scene: &SyntheticScene,
        extent: [u32; 2],
        presenter: Option<&SurfacePresenter>,
    ) -> Result<ContributionCandidate, FrameError> {
        use crate::contribution::SecondaryViewError;

        let prepared = self.prepared.require_3d_mut()?;
        prepared
            .prepare_secondary_views(
                queue,
                &contribution.secondary_view_slots(),
                extent,
                &scene.local_lights,
            )
            .map_err(|error| match error {
                SecondaryViewError::RecordLimit
                | SecondaryViewError::LightingLimit
                | SecondaryViewError::ShaderLimit => {
                    FrameError::gpu("secondary view preparation", error)
                }
                _ => FrameError::SecondaryView(error),
            })?;
        let surface = prepared.scene_surface_with_views(
            queue,
            contribution.secondary_views_enabled(),
            extent,
        );
        let mut candidate = contribution.prepare_candidate(&surface)?;
        candidate
            .graph
            .validate()
            .map_err(FrameError::EffectGraph)?;
        candidate
            .graph
            .validate_draw_targets(prepared.capabilities(), |index| {
                candidate.draw_targets.get(&index)
            })
            .map_err(FrameError::EffectGraph)?;
        prepared.set_contribution_owners(candidate.owners(contribution));
        prepared.set_effect_graph(candidate.graph.clone());
        let mut passes = candidate.passes;
        passes.upload |= prepared.secondary_view_count() != 0;
        prepared.set_contribution_passes(passes);
        self.slots = prepare_slots(&self.prepared, queue, extent, presenter.into())?;
        self.bind_presenter(presenter)?;
        if !candidate.initialization.is_empty()
            && let Some(submission) = self
                .prepared
                .capabilities()
                .site()
                .initialize(queue, std::mem::take(&mut candidate.initialization))
        {
            self.prepared
                .capabilities()
                .device()
                .poll(wgpu::PollType::Wait {
                    submission_index: Some(submission),
                    timeout: Some(crate::device::GPU_WAIT),
                })
                .map_err(|error| FrameError::gpu("3D contribution initialization", error))?;
        }
        Ok(candidate)
    }

    pub(crate) fn bind_presenter(
        &mut self,
        presenter: Option<&SurfacePresenter>,
    ) -> Result<(), FrameError> {
        bind_presenter(&self.prepared, &mut self.slots, presenter)
    }
}

#[cfg(not(target_arch = "wasm32"))]
/// A scene keeps to the maps while the contribution that refused its rays is attached.
pub(crate) fn contribution_admission(
    selection: RayStructureSelection,
    refused: bool,
) -> RayStructureSelection {
    if selection == RayStructureSelection::Enabled && refused {
        RayStructureSelection::UnsupportedContribution
    } else {
        selection
    }
}

/// Who refused a scene that traces rays, and why, for a tool to show.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn refusal(contribution: &dyn FeatureEntry, error: &FrameError) -> Arc<str> {
    format!(
        "{} refused: {}",
        contribution.name(),
        error.contribution_diagnostic()
    )
    .into()
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) fn is_candidate_transition(selection: RayStructureSelection) -> bool {
    matches!(
        selection,
        RayStructureSelection::Enabled | RayStructureSelection::PreparationFailed
    )
}

// The same retry decision encloses the initial scene and all render-owner
// transitions. Each attempt returns owned resources for installation.
pub(crate) async fn prepare_3d_transition<T>(
    selection: RayStructureSelection,
    failed: impl FnOnce(&FrameError),
    mut attempt: impl AsyncFnMut(RayStructureSelection) -> Result<T, FrameError>,
) -> Result<T, FrameError> {
    match attempt(selection).await {
        Err(error) if selection == RayStructureSelection::Enabled => {
            failed(&error);
            attempt(RayStructureSelection::PreparationFailed).await
        }
        result => result,
    }
}

pub(crate) async fn validate_attempt<T>(
    capabilities: &DeviceContext,
    selection: RayStructureSelection,
    attempt: impl AsyncFnOnce() -> Result<T, FrameError>,
) -> Result<T, FrameError> {
    let attempt = async || {
        let pipelines = CompileTogether::begin();
        // Boxed, because a preparation's state is kilobytes and this keeps it out of every caller's.
        let prepared = Box::pin(attempt()).await;
        let compiled = pipelines.finish();
        let prepared = prepared?;
        compiled.map_err(FrameError::Render)?;
        Ok(prepared)
    };
    #[cfg(not(target_arch = "wasm32"))]
    if is_candidate_transition(selection) {
        let device = capabilities.device();
        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let memory = device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = attempt().await;
        let errors = [validation, memory, internal].map(wgpu::ErrorScopeGuard::pop);
        let [validation, memory, internal] = errors;
        if let Some(error) = validation.await.or(memory.await).or(internal.await) {
            return Err(FrameError::gpu("3D scene preparation", error));
        }
        return result;
    }
    #[cfg(target_arch = "wasm32")]
    let _ = (capabilities, selection);
    attempt().await
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct SceneTransition<R = PreparedRenderer, S = Vec<FrameSlot>, V = SyntheticView> {
    pub(crate) scene: PreparedScene<R, S>,
    view: V,
    contribution: Option<Box<ContributionCandidate>>,
    inherit_rows: bool,
    refusal: Option<Arc<str>>,
}

#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ScenePublicationTarget<'a, R, S, V> {
    pub(crate) prepared: &'a mut R,
    pub(crate) slots: &'a mut S,
    pub(crate) view: &'a mut V,
    pub(crate) contribution: Option<&'a mut dyn FeatureEntry>,
}

#[cfg(not(target_arch = "wasm32"))]
impl<R, S, V> SceneTransition<R, S, V> {
    pub(crate) fn new(
        scene: PreparedScene<R, S>,
        view: V,
        contribution: Option<ContributionCandidate>,
        inherit_rows: bool,
        refusal: Option<Arc<str>>,
    ) -> Self {
        Self {
            scene,
            view,
            contribution: contribution.map(Box::new),
            inherit_rows,
            refusal,
        }
    }

    pub(crate) fn includes_contribution(&self) -> bool {
        self.contribution.is_some()
    }

    pub(crate) fn refusal(&self) -> Option<Arc<str>> {
        self.refusal.clone()
    }

    pub(crate) fn commit(
        mut self,
        target: ScenePublicationTarget<'_, R, S, V>,
        current: impl FnOnce() -> bool,
        prepare_install: impl FnOnce(&mut R, &mut R, bool),
    ) -> bool {
        if !current() {
            return false;
        }
        if let Some(member) = self.contribution {
            let Some(owner) = target.contribution else {
                return false;
            };
            (*member).commit(owner);
        }
        prepare_install(target.prepared, &mut self.scene.prepared, self.inherit_rows);
        *target.prepared = self.scene.prepared;
        *target.slots = self.scene.slots;
        *target.view = self.view;
        true
    }
}

pub(crate) enum ScenePublication {
    Legacy(PreparedScene, Option<SyntheticView>),
    #[cfg(not(target_arch = "wasm32"))]
    Candidate(SceneTransition),
}

#[cfg(not(target_arch = "wasm32"))]
#[derive(Clone, Copy)]
pub(crate) struct TransitionInputs<'a> {
    pub(crate) capabilities: &'a DeviceContext,
    pub(crate) queue: &'a wgpu::Queue,
    pub(crate) extent: [u32; 2],
    pub(crate) presenter: Option<&'a SurfacePresenter>,
    pub(crate) frame: &'a SceneFrame,
    pub(crate) exposure: f32,
}

/// What a program built for 2D scenes answers when it is asked for a 3D one.
#[cfg(thrum_flat)]
pub(crate) const FLAT: &str = "this program was built for 2D scenes and was asked for a 3D one";

#[cfg(thrum_flat)]
pub(crate) async fn prepare_scene(
    _: &DeviceContext,
    _: &wgpu::Queue,
    _: &SyntheticScene,
    _: FrameLighting,
    _: f32,
    _: [u32; 2],
    _: Destination,
    _: ContributionPasses,
    _: crate::timing::ContributionOwners,
    _: crate::contribution::EffectGraph,
    _: Option<RetainedRayMeshes>,
    _: RayStructureSelection,
    _: Option<SpriteInputs>,
) -> Result<PreparedScene, FrameError> {
    Err(FrameError::InvalidState(FLAT))
}

#[cfg(not(thrum_flat))]
pub(crate) async fn prepare_scene(
    capabilities: &DeviceContext,
    queue: &wgpu::Queue,
    scene: &SyntheticScene,
    lighting: FrameLighting,
    exposure: f32,
    extent: [u32; 2],
    destination: Destination,
    contribution_passes: ContributionPasses,
    contribution_owners: crate::timing::ContributionOwners,
    effect_graph: crate::contribution::EffectGraph,
    retained_ray_meshes: Option<RetainedRayMeshes>,
    selection: RayStructureSelection,
    interface: Option<SpriteInputs>,
) -> Result<PreparedScene, FrameError> {
    let mut prepared = PreparedSynthetic::prepare_host_candidate(
        capabilities,
        queue,
        scene,
        lighting,
        exposure,
        retained_ray_meshes,
        selection,
    )
    .await
    .map_err(|error| FrameError::gpu("scene prepare", error))?;
    prepared.interface_inputs = interface;
    prepared.set_contribution_passes(contribution_passes);
    prepared.set_contribution_owners(contribution_owners);
    prepared.set_effect_graph(effect_graph);
    let prepared = PreparedRenderer::ThreeD(Solid::new(prepared));
    let slots = prepare_capture_slots(&prepared, queue, extent, destination, CaptureSource::Sdr)?;
    Ok(PreparedScene { prepared, slots })
}

pub(crate) async fn prepare_sprites(
    capabilities: &DeviceContext,
    queue: &wgpu::Queue,
    scene: crate::sprite::SpriteScene,
    extent: [u32; 2],
    profile: Option<SurfaceProfile>,
    interface: Option<SpriteInputs>,
) -> Result<PreparedScene, FrameError> {
    let pipelines = CompileTogether::begin();
    let mut scene = PreparedSprites::prepare(capabilities, queue, scene)
        .await
        .map_err(|error| FrameError::gpu("sprite scene prepare", error))?;
    scene.interface_inputs = interface;
    let prepared = PreparedRenderer::TwoD(Box::new(scene));
    let destination = Destination::sprite(profile);
    let slots = prepare_slots(&prepared, queue, extent, destination)?;
    pipelines.finish().map_err(FrameError::Render)?;
    Ok(PreparedScene { prepared, slots })
}
