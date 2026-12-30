//! Detached reconstruction bound to the exact device, scene and mesh publication
//! from which it was requested. No live frame owner or world travels with a build.

use crate::{
    capabilities::DeviceContext,
    contribution::ContributionPasses,
    device::creation::{CreationPhase, CreationRegion, Ledger},
    error::frame::FrameError,
    resources::presentation::{SurfacePresenter, SurfaceProfile},
    runtime_host::{
        input::SceneFrame,
        prepare::{self, PreparedScene, ScenePublication, prepare_scene, prepare_sprites},
        renderer::PreparedRenderer,
        targets,
    },
    solid::Solid,
    sprite::{InterfaceConfig, interface::PreparedInterface},
    synthetic::{
        FrameLighting, PreparedSynthetic, SyntheticScene, SyntheticView,
        mesh_rows::RowPublicationIdentity,
    },
};
use std::sync::Arc;

/// Retained CPU presentation inputs for one device reconstruction attempt.
/// Creating or consuming this snapshot never transfers or advances the world.
/// Camera and dynamic lighting policy are sampled again at publication.
pub struct DevicePrepareInputs {
    base_device: wgpu::Device,
    base_generation: u64,
    owner: Arc<()>,
    scene: RetainedScene,
    interface: Option<InterfaceConfig>,
    render_extent: [u32; 2],
    row_publication: Option<RowPublicationIdentity>,
}

enum RetainedScene {
    ThreeD(Solid<RetainedThreeD>),
    TwoD(crate::sprite::SpriteScene),
}

struct RetainedThreeD {
    scene: SyntheticScene,
    lighting: FrameLighting,
    exposure: f32,
    contribution_passes: ContributionPasses,
}

/// Complete replacement resources, bound to one host and its base generation.
/// The platform must reject a lost candidate device before publication.
pub struct PreparedDevice {
    base_generation: u64,
    owner: Arc<()>,
    capabilities: DeviceContext,
    queue: wgpu::Queue,
    scene: Option<PreparedScene>,
    interface: Option<Box<PreparedInterface>>,
    presenter: Option<SurfacePresenter>,
    creations: Ledger,
    render_extent: [u32; 2],
    row_publication: Option<RowPublicationIdentity>,
}

impl PreparedDevice {
    /// Fit the candidate to a surface resized during detached preparation.
    /// This touches only the candidate device and retains it on failure.
    /// # Errors
    /// Refuses an invalid extent, consumed candidate or absent presenter.
    pub fn resize_surface(&mut self, extent: [u32; 2]) -> Result<(), FrameError> {
        if self.scene.is_none() {
            return Err(FrameError::InvalidState(
                "device replacement already published",
            ));
        }
        if self
            .scene
            .as_ref()
            .is_some_and(|scene| matches!(scene.prepared, PreparedRenderer::TwoD(_)))
        {
            return self.resize_scene_surface(extent);
        }
        let _region = self
            .creations
            .region(CreationPhase::Recovery, "device-resize");
        self.presenter
            .as_mut()
            .ok_or(FrameError::InvalidState(
                "candidate has no surface presenter",
            ))?
            .resize(self.capabilities.device(), extent)
            .map_err(|error| FrameError::gpu("replacement surface resize", error))
    }
    /// Refit both candidate scene targets and presenter after an oriented resize.
    /// # Errors
    /// Refuses zero/invalid extents or a consumed candidate without publication.
    pub fn resize_scene_surface(&mut self, extent: [u32; 2]) -> Result<(), FrameError> {
        let scene = self.scene.as_mut().ok_or(FrameError::InvalidState(
            "device replacement already published",
        ))?;
        let presenter = self.presenter.as_ref().ok_or(FrameError::InvalidState(
            "candidate has no surface presenter",
        ))?;
        if extent == self.render_extent && extent == presenter.extent() {
            return Ok(());
        }
        let _region = self
            .creations
            .region(CreationPhase::Recovery, "device-scene-resize");
        let presenter = presenter
            .refit(extent, extent)
            .map_err(|error| FrameError::gpu("replacement scene resize", error))?;
        let mut slots =
            targets::prepare_slots(&scene.prepared, &self.queue, extent, (&presenter).into())?;
        targets::bind_presenter(&scene.prepared, &mut slots, Some(&presenter))?;
        scene.slots = slots;
        self.presenter = Some(presenter);
        self.render_extent = extent;
        Ok(())
    }
}

impl DevicePrepareInputs {
    /// Prepare on a different device with a strictly newer platform generation.
    /// `queue` must be the queue returned with `capabilities`' device. As with
    /// initial preparation, this caller-owned pairing is not privately probed.
    /// `surface` describes a valid nonzero prepared extent; the platform may
    /// defer configuring an actual zero-sized surface until it becomes usable.
    /// # Errors
    /// Returns stale device/generation, invalid scene/profile or GPU preparation
    /// failure. The source host retains its world and CPU inputs for retry.
    pub async fn prepare(
        self,
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        surface: Option<SurfaceProfile>,
    ) -> Result<PreparedDevice, FrameError> {
        if capabilities.generation() <= self.base_generation
            || capabilities.matches(&self.base_device)
        {
            return Err(FrameError::InvalidState(
                "device replacement requires a different, newer device",
            ));
        }
        let creations = capabilities.device().ledger();
        let build = creations.region(CreationPhase::Recovery, "device");
        let interface =
            PreparedInterface::prepare_optional(capabilities, queue, self.interface.as_ref())
                .await?;
        let (scene, presenter, render_extent) = match self.scene {
            RetainedScene::ThreeD(inputs) => {
                let extent = self.render_extent;
                let selection = inputs.scene.ray_admission(capabilities);
                let failed = |error: &FrameError| capabilities.rays_failed(error);
                let (scene, presenter) =
                    prepare::prepare_3d_transition(selection, failed, async |selection| {
                        prepare::validate_attempt(capabilities, selection, async || {
                            let mut scene = prepare_scene(
                                capabilities,
                                queue,
                                &inputs.scene,
                                inputs.lighting,
                                inputs.exposure,
                                extent,
                                targets::Destination::surface(surface.is_some()),
                                inputs.contribution_passes,
                                crate::timing::ContributionOwners::default(),
                                crate::contribution::EffectGraph::default(),
                                None,
                                selection,
                                interface.as_deref().map(PreparedInterface::inputs),
                            )
                            .await?;
                            let presenter =
                                prepare_presenter(capabilities, extent, surface).await?;
                            scene.bind_presenter(presenter.as_ref())?;
                            Ok((scene, presenter))
                        })
                        .await
                    })
                    .await?;
                (scene, presenter, extent)
            }
            RetainedScene::TwoD(sprites) => {
                let extent = surface.map_or(self.render_extent, |profile| profile.extent);
                let mut scene = prepare_sprites(
                    capabilities,
                    queue,
                    sprites,
                    extent,
                    surface,
                    interface.as_deref().map(PreparedInterface::inputs),
                )
                .await?;
                let presenter = prepare_presenter(capabilities, extent, surface).await?;
                scene.bind_presenter(presenter.as_ref())?;
                (scene, presenter, extent)
            }
        };
        drop(build);
        Ok(PreparedDevice {
            base_generation: self.base_generation,
            owner: self.owner,
            capabilities: capabilities.clone(),
            queue: queue.clone(),
            scene: Some(scene),
            interface,
            presenter,
            creations,
            render_extent,
            row_publication: self.row_publication,
        })
    }
}

async fn prepare_presenter(
    capabilities: &DeviceContext,
    extent: [u32; 2],
    profile: Option<SurfaceProfile>,
) -> Result<Option<SurfacePresenter>, FrameError> {
    if let Some(profile) = profile {
        let presenter = SurfacePresenter::prepare(capabilities, extent, profile)
            .await
            .map_err(|error| FrameError::gpu("replacement presenter", error))?;
        Ok(Some(presenter))
    } else {
        Ok(None)
    }
}

/// Reusing a platform generation cannot authorize another host's parked scene.
#[derive(Clone, Copy)]
pub(crate) struct DeviceOwner<'a> {
    pub(crate) device: &'a wgpu::Device,
    pub(crate) generation: u64,
    pub(crate) scene: &'a Arc<()>,
}

impl DevicePrepareInputs {
    pub(crate) fn retain(
        owner: DeviceOwner<'_>,
        prepared: &PreparedRenderer,
        recipe: &SyntheticScene,
        extent: [u32; 2],
        interface: Option<&PreparedInterface>,
        frame: impl FnOnce() -> Result<SceneFrame, FrameError>,
    ) -> Result<Self, FrameError> {
        let scene = match prepared {
            PreparedRenderer::ThreeD(prepared) => {
                let frame = frame()?;
                let mut scene = recipe.clone();
                scene.view = frame.view;
                RetainedScene::ThreeD(Solid::new(RetainedThreeD {
                    scene,
                    lighting: frame.lighting,
                    exposure: prepared.fallback_exposure(),
                    contribution_passes: prepared.contribution_passes(),
                }))
            }
            PreparedRenderer::TwoD(prepared) => RetainedScene::TwoD(prepared.scene.clone()),
        };
        Ok(Self {
            base_device: owner.device.clone(),
            base_generation: owner.generation,
            owner: Arc::clone(owner.scene),
            scene,
            interface: interface.map(PreparedInterface::config),
            render_extent: extent,
            row_publication: prepared
                .three_d()
                .and_then(PreparedSynthetic::mesh_row_publication),
        })
    }

    pub(crate) fn can_restore(&self, owner: DeviceOwner<'_>, extent: [u32; 2]) -> bool {
        Arc::ptr_eq(&self.owner, owner.scene)
            && self.base_generation == owner.generation
            && self.base_device == *owner.device
            && self.render_extent == extent
    }
}

/// Borrow just one candidate for publication. Its generation, current row
/// publication and previous device have all been checked before any scene
/// can be taken from it.
pub(crate) struct AcceptedDevice<'a> {
    candidate: &'a mut PreparedDevice,
    creations: Ledger,
    build: CreationRegion,
}

/// Released only after the scene has passed its current view policy.
pub(crate) struct DeviceResources {
    pub(crate) device: wgpu::Device,
    pub(crate) queue: wgpu::Queue,
    pub(crate) generation: u64,
    pub(crate) interface: Option<Box<PreparedInterface>>,
    pub(crate) presenter: Option<SurfacePresenter>,
}

impl PreparedDevice {
    pub(crate) fn admit(
        &mut self,
        owner: DeviceOwner<'_>,
        prepared: &PreparedRenderer,
    ) -> Result<AcceptedDevice<'_>, FrameError> {
        if !Arc::ptr_eq(&self.owner, owner.scene)
            || self.base_generation != owner.generation
            || self.capabilities.generation() <= owner.generation
            || self.capabilities.matches(owner.device)
        {
            return Err(FrameError::InvalidState(
                "stale or foreign device replacement",
            ));
        }
        let creations = self.creations.clone();
        let build = creations.region(CreationPhase::Recovery, "publish-device");
        let scene = self.scene.as_ref().ok_or(FrameError::InvalidState(
            "device replacement already published",
        ))?;
        if let Some(previous) = prepared.three_d() {
            let replacement = scene.prepared.require_3d()?;
            if !replacement.has_current_mesh_rows(previous) {
                return Err(FrameError::InvalidState(
                    "stale mesh rows in device replacement",
                ));
            }
            if self.row_publication != previous.mesh_row_publication() {
                return Err(FrameError::InvalidState(
                    "stale mesh row publication in device replacement",
                ));
            }
        }
        Ok(AcceptedDevice {
            candidate: self,
            creations,
            build,
        })
    }
}

impl AcceptedDevice<'_> {
    pub(crate) fn extent(&self) -> [u32; 2] {
        self.candidate.render_extent
    }

    /// The ray candidate takes ownership of all prepared scene resources in one step.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn stage(
        &mut self,
        frame: &SceneFrame,
        stage: impl FnOnce(
            crate::capabilities::RayStructureSelection,
            PreparedScene,
            prepare::TransitionInputs<'_>,
        ) -> Result<prepare::SceneTransition, FrameError>,
    ) -> Result<Option<ScenePublication>, FrameError> {
        let candidate = &mut *self.candidate;
        let renderer = candidate
            .scene
            .as_ref()
            .ok_or(FrameError::InvalidState(
                "device replacement already published",
            ))?
            .prepared
            .require_3d()?;
        let selection = renderer.ray_structure_selection();
        if !prepare::is_candidate_transition(selection) {
            return Ok(None);
        }
        let inputs = prepare::TransitionInputs {
            capabilities: &candidate.capabilities,
            queue: &candidate.queue,
            extent: candidate.render_extent,
            presenter: candidate.presenter.as_ref(),
            frame,
            exposure: renderer.fallback_exposure(),
        };
        let scene = candidate.scene.take().ok_or(FrameError::InvalidState(
            "device replacement already published",
        ))?;
        stage(selection, scene, inputs)
            .map(ScenePublication::Candidate)
            .map(Some)
    }

    /// A camera or packing refusal leaves the detached scene available for retry.
    pub(crate) fn refresh(
        &mut self,
        update: impl FnOnce(&mut PreparedScene, &wgpu::Queue) -> Result<SyntheticView, FrameError>,
    ) -> Result<ScenePublication, FrameError> {
        let scene = self
            .candidate
            .scene
            .as_mut()
            .ok_or(FrameError::InvalidState(
                "device replacement already published",
            ))?;
        let view = update(scene, &self.candidate.queue)?;
        Ok(ScenePublication::Legacy(self.take()?, Some(view)))
    }

    pub(crate) fn sprites(&mut self) -> Result<ScenePublication, FrameError> {
        Ok(ScenePublication::Legacy(self.take()?, None))
    }

    fn take(&mut self) -> Result<PreparedScene, FrameError> {
        self.candidate.scene.take().ok_or(FrameError::InvalidState(
            "device replacement already published",
        ))
    }

    /// Move the remaining device handles together. Mark the ledger ready only after
    /// the host has installed all resources and rebuilt any in-place contribution.
    pub(crate) fn finish(self, install: impl FnOnce(DeviceResources)) -> Ledger {
        debug_assert!(self.candidate.scene.is_none());
        install(DeviceResources {
            device: wgpu::Device::clone(self.candidate.capabilities.device()),
            queue: self.candidate.queue.clone(),
            generation: self.candidate.capabilities.generation(),
            interface: self.candidate.interface.take(),
            presenter: self.candidate.presenter.take(),
        });
        drop(self.build);
        self.creations.ready();
        self.creations
    }
}
