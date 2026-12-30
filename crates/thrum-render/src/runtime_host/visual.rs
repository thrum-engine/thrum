//! Prepared replacement resources, host-bound until GPU-safe installation.

use crate::{
    capabilities::DeviceContext,
    contribution::ContributionPasses,
    resources::presentation::{SurfacePresenter, SurfaceProfile},
    synthetic::{FrameLighting, RetainedRayMeshes, SyntheticScene},
};
use crate::{
    capabilities::RayStructureSelection,
    device::creation::{CreationPhase, Detached},
    error::frame::FrameError,
    runtime_host::{
        input::SceneFrame,
        prepare::{self, PreparedScene, ScenePublication, prepare_scene},
        renderer::PreparedRenderer,
        targets,
    },
    sprite::interface::SpriteInputs,
    synthetic::SyntheticView,
};
use std::sync::Arc;

/// A detached copy of the scene and executor handles for preparing one cooked
/// visual generation without borrowing the ticking host.
pub struct VisualPrepareInputs {
    recipe: Option<VisualRecipe>,
}

struct VisualRecipe {
    refuses_rays: bool,
    interface_inputs: Option<SpriteInputs>,
    queue: wgpu::Queue,
    capabilities: DeviceContext,
    scene: SyntheticScene,
    retained_ray_meshes: Option<RetainedRayMeshes>,
    destination: targets::Destination,
    contribution_passes: ContributionPasses,
    contribution_owners: crate::timing::ContributionOwners,
    effect_graph: crate::contribution::EffectGraph,
    render_extent: [u32; 2],
    owner: Arc<()>,
    creations: Detached,
}

/// Prepared product and GPU targets awaiting an extraction-barrier selection.
/// Keep this value across a busy frame ring and retry publication later.
pub struct PreparedVisual {
    lighting: FrameLighting,
    revision: Option<[u8; 32]>,
    scene: Option<PreparedScene>,
    owner: Arc<()>,
    extent: Option<([u32; 2], SurfacePresenter)>,
}

impl VisualPrepareInputs {
    pub(crate) fn retain(
        prepared: &PreparedRenderer,
        scene: &SyntheticScene,
        queue: &wgpu::Queue,
        interface_inputs: Option<SpriteInputs>,
        destination: targets::Destination,
        render_extent: [u32; 2],
        owner: &Arc<()>,
        creations: Detached,
        refuses_rays: bool,
    ) -> Self {
        Self {
            recipe: prepared.three_d().map(|renderer| VisualRecipe {
                queue: queue.clone(),
                capabilities: prepared.capabilities().clone(),
                retained_ray_meshes: renderer.retained_ray_meshes(),
                scene: scene.clone(),
                contribution_passes: renderer.contribution_passes(),
                contribution_owners: renderer.contribution_owners().clone(),
                effect_graph: renderer.effect_graph().clone(),
                owner: Arc::clone(owner),
                destination,
                render_extent,
                interface_inputs,
                creations,
                refuses_rays,
            }),
        }
    }

    fn into_recipe(self) -> Result<VisualRecipe, FrameError> {
        self.recipe.ok_or(FrameError::InvalidState(
            "2D scene refuses a 3D visual replacement",
        ))
    }

    /// Build a complete presentation generation off the authoritative tick path.
    /// # Errors
    /// Returns a GPU preparation fault without affecting the running host.
    pub async fn prepare(
        self,
        lighting: FrameLighting,
        exposure: f32,
        revision: Option<[u8; 32]>,
    ) -> Result<PreparedVisual, FrameError> {
        Box::pin(
            self.into_recipe()?
                .prepare_bound(lighting, exposure, revision, None),
        )
        .await
    }

    /// Prepare a bounded scene/provider extent replacement on a worker, including
    /// its presenter. The active host remains usable throughout.
    /// # Errors
    /// Refuses invalid extents or GPU preparation without changing the live view.
    pub async fn prepare_extent(
        self,
        extent: [u32; 2],
        mut profile: SurfaceProfile,
        lighting: FrameLighting,
        exposure: f32,
    ) -> Result<PreparedVisual, FrameError> {
        if extent.contains(&0) {
            return Err(FrameError::InvalidState("extent must be nonzero"));
        }
        let mut recipe = self.into_recipe()?;
        recipe.render_extent = extent;
        profile.extent = extent;
        Box::pin(recipe.prepare_bound(lighting, exposure, None, Some(profile))).await
    }
}

impl VisualRecipe {
    async fn prepare_bound(
        self,
        lighting: FrameLighting,
        exposure: f32,
        revision: Option<[u8; 32]>,
        surface_profile: Option<SurfaceProfile>,
    ) -> Result<PreparedVisual, FrameError> {
        let region = self
            .creations
            .region(CreationPhase::Transition, "prepare-visual");
        let admission = prepare::contribution_admission(
            self.scene.ray_admission(&self.capabilities),
            self.refuses_rays,
        );
        let failed = |error: &FrameError| self.capabilities.rays_failed(error);
        let (scene, presenter) =
            prepare::prepare_3d_transition(admission, failed, async |selection| {
                prepare::validate_attempt(&self.capabilities, selection, async || {
                    let (passes, owners, graph) = if prepare::is_candidate_transition(selection) {
                        (
                            ContributionPasses::default(),
                            crate::timing::ContributionOwners::default(),
                            crate::contribution::EffectGraph::default(),
                        )
                    } else {
                        (
                            self.contribution_passes,
                            self.contribution_owners.clone(),
                            self.effect_graph.clone(),
                        )
                    };
                    let mut scene = prepare_scene(
                        &self.capabilities,
                        &self.queue,
                        &self.scene,
                        lighting,
                        exposure,
                        self.render_extent,
                        if surface_profile.is_some() {
                            targets::Destination::surface(true)
                        } else {
                            self.destination
                        },
                        passes,
                        owners,
                        graph,
                        self.retained_ray_meshes.clone(),
                        selection,
                        self.interface_inputs.clone(),
                    )
                    .await?;
                    let presenter = if let Some(profile) = surface_profile {
                        let presenter = SurfacePresenter::prepare(
                            &self.capabilities,
                            self.render_extent,
                            profile,
                        )
                        .await
                        .map_err(|error| FrameError::gpu("extent presenter", error))?;
                        scene.bind_presenter(Some(&presenter))?;
                        Some(presenter)
                    } else {
                        None
                    };
                    Ok((scene, presenter))
                })
                .await
            })
            .await?;
        drop(region);
        Ok(PreparedVisual {
            lighting,
            revision,
            scene: Some(scene),
            owner: self.owner,
            extent: presenter.map(|presenter| (self.render_extent, presenter)),
        })
    }
}

/// Borrow one unconsumed generation while sampling the frame to install with it.
pub(crate) struct AcceptedVisual<'a> {
    candidate: &'a mut PreparedVisual,
    selection: RayStructureSelection,
    pub(crate) extent: [u32; 2],
    pub(crate) lighting: FrameLighting,
}

pub(crate) struct VisualGeneration {
    pub(crate) lighting: FrameLighting,
    pub(crate) revision: Option<[u8; 32]>,
    pub(crate) extent: Option<([u32; 2], SurfacePresenter)>,
}

const CONSUMED: FrameError = FrameError::InvalidState("visual candidate already published");

impl PreparedVisual {
    pub(crate) fn validate_owner(&self, owner: &Arc<()>) -> Result<(), FrameError> {
        if Arc::ptr_eq(&self.owner, owner) {
            Ok(())
        } else {
            Err(FrameError::InvalidState(
                "stale or foreign visual candidate",
            ))
        }
    }

    pub(crate) fn request(
        &mut self,
        current_extent: [u32; 2],
    ) -> Result<AcceptedVisual<'_>, FrameError> {
        let selection = self
            .scene
            .as_ref()
            .ok_or(CONSUMED)?
            .prepared
            .require_3d()?
            .ray_structure_selection();
        Ok(AcceptedVisual {
            selection,
            extent: self
                .extent
                .as_ref()
                .map_or(current_extent, |(extent, _)| *extent),
            lighting: self.lighting,
            candidate: self,
        })
    }
}

impl AcceptedVisual<'_> {
    pub(crate) fn needs_staging(&self) -> bool {
        prepare::is_candidate_transition(self.selection)
    }

    /// The attached contribution must see the candidate presenter when both change.
    pub(crate) fn stage(
        &mut self,
        presenter: Option<&SurfacePresenter>,
        queue: &wgpu::Queue,
        frame: &SceneFrame,
        stage: impl FnOnce(
            RayStructureSelection,
            PreparedScene,
            prepare::TransitionInputs<'_>,
        ) -> Result<prepare::SceneTransition, FrameError>,
    ) -> Result<ScenePublication, FrameError> {
        let scene = self.candidate.scene.take().ok_or(CONSUMED)?;
        let capabilities = scene.prepared.capabilities().clone();
        let exposure = scene.prepared.require_3d()?.fallback_exposure();
        let replacement = self
            .candidate
            .extent
            .as_ref()
            .map(|(_, presenter)| presenter);
        let inputs = prepare::TransitionInputs {
            capabilities: &capabilities,
            queue,
            frame,
            extent: self.extent,
            exposure,
            presenter: replacement.or(presenter),
        };
        stage(self.selection, scene, inputs).map(ScenePublication::Candidate)
    }

    /// Retain the detached generation until its bindings, camera and instance upload succeed.
    pub(crate) fn refresh(
        &mut self,
        presenter: Option<&SurfacePresenter>,
        update: impl FnOnce(&mut PreparedScene) -> Result<SyntheticView, FrameError>,
    ) -> Result<ScenePublication, FrameError> {
        let scene = self.candidate.scene.as_mut().ok_or(CONSUMED)?;
        if self.candidate.extent.is_none() {
            scene.bind_presenter(presenter)?;
        }
        let view = update(scene)?;
        Ok(ScenePublication::Legacy(
            self.candidate.scene.take().ok_or(CONSUMED)?,
            Some(view),
        ))
    }

    pub(crate) fn finish(self) -> VisualGeneration {
        debug_assert!(self.candidate.scene.is_none());
        VisualGeneration {
            lighting: self.lighting,
            revision: self.candidate.revision,
            extent: self.candidate.extent.take(),
        }
    }
}

#[cfg(test)]
mod tests;
