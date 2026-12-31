//! Public 3D entry points turn an authored scene into a prepared renderer,
//! its first CPU publication and the frame ring the scheduler owns.

use crate::{
    capabilities::DeviceContext,
    contribution::ContributionPasses,
    device::creation::CreationPhase,
    extract::RenderExtractor,
    resources::presentation::{PresentError, SurfacePresenter},
    runtime::{FrameConfig, FrameError, FrameWorld, RenderWorld, SceneSource, publication_source},
    runtime_host::{
        prepare,
        scene::{ReplacementInputs, SceneState},
        targets,
    },
    synthetic::SyntheticScene,
};

impl<W: FrameWorld, V: SceneSource<W::Page>> RenderWorld<W, V> {
    /// Prepare a bounded renderer using the caller's selected device generation.
    /// `queue` must be the queue returned with `capabilities`' device; the
    /// platform owns this pairing and the renderer does not privately probe it.
    /// # Errors
    /// Returns invalid extent, initial publication or GPU preparation failure.
    pub async fn new(
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        config: FrameConfig,
        world: W,
        source: V,
        scene: SyntheticScene,
        exposure: f32,
    ) -> Result<Self, FrameError> {
        let mut host = Box::pin(Self::new_preparing(
            capabilities,
            queue,
            config,
            world,
            source,
            scene,
            exposure,
        ))
        .await?;
        host.finish_preparation();
        Ok(host)
    }

    /// Prepare the base 3D scene while leaving the initial device generation unpublished.
    /// Attach required startup contributions, then call [Self::finish_preparation] before drawing.
    ///
    /// # Errors
    /// Returns invalid extent, initial publication or GPU preparation failure.
    pub async fn new_preparing(
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        config: FrameConfig,
        mut world: W,
        source: V,
        scene: SyntheticScene,
        exposure: f32,
    ) -> Result<Self, FrameError> {
        let [width, height] = config.render_extent;
        if width == 0 || height == 0 {
            return Err(FrameError::InvalidState("render extent must be nonzero"));
        }
        let capacity = scene.instances.len();
        let mut extractor = RenderExtractor::new(capacity, capacity);
        let initial = world.publication()?;
        let initial_source = publication_source(&initial);
        if initial_source != world.source() {
            return Err(FrameError::InvalidState(
                "initial publication is not current",
            ));
        }
        let initial_extracted = source.extract(&mut extractor, &initial.page);
        drop(initial);
        if extractor.frame().source() != Some(initial_source) {
            return Err(FrameError::InvalidState(
                "initial extraction source does not match its publication",
            ));
        }
        let creations = capabilities.device().ledger();
        let build = creations.region(CreationPhase::Build, "host");
        let interface = crate::sprite::interface::PreparedInterface::prepare_optional(
            capabilities,
            queue,
            source.interface_config().as_ref(),
        )
        .await?;
        let mut scene = SceneState::new(scene).for_inspector(source.is_inspector());
        scene.apply_display(extractor.frame(), false);
        let initial_frame = source.scene_view(world.source(), 0.0, config.render_extent, None)?;
        *scene.view_for_commit() = initial_frame.view;
        let (gpu, presenter) = prepare::prepare_3d_transition(
            scene.recipe().ray_admission(capabilities),
            |error| capabilities.rays_failed(error),
            async |selection| {
                prepare::validate_attempt(capabilities, selection, async || {
                    let mut gpu = prepare::prepare_scene(
                        capabilities,
                        queue,
                        scene.recipe(),
                        initial_frame.lighting,
                        exposure,
                        config.render_extent,
                        targets::Destination::surface(config.surface.is_some()),
                        ContributionPasses::default(),
                        crate::timing::ContributionOwners::default(),
                        crate::contribution::EffectGraph::default(),
                        None,
                        selection,
                        interface
                            .as_deref()
                            .map(crate::sprite::interface::PreparedInterface::inputs),
                    )
                    .await?;
                    let presenter = match config.surface {
                        Some(profile) => Some(
                            SurfacePresenter::prepare(capabilities, config.render_extent, profile)
                                .await
                                .map_err(|error| match error {
                                    PresentError::Extent => {
                                        FrameError::InvalidState("invalid surface extent")
                                    }
                                    PresentError::UnsupportedFormat => {
                                        FrameError::InvalidState("unsupported surface format")
                                    }
                                    error => FrameError::gpu("surface prepare", error),
                                })?,
                        ),
                        None => None,
                    };
                    gpu.bind_presenter(presenter.as_ref())?;
                    Ok((gpu, presenter))
                })
                .await
            },
        )
        .await?;
        drop(build);
        Ok(Self::from_prepared(
            capabilities,
            queue,
            config.render_extent,
            world,
            source,
            scene,
            extractor,
            initial_source,
            initial_extracted,
            gpu,
            presenter,
            interface,
        ))
    }

    /// Optional entity-row reader retained with the scene through reconstruction.
    pub fn mesh_rows(&self) -> Option<crate::synthetic::mesh_rows::MeshRows> {
        self.active_scene().mesh_rows()
    }

    /// Replace the prepared 3D scene and optional interface on the existing device and surface
    /// between two frames, keeping the device, queue, presenter and world. An attached scene
    /// contribution is detached; attach its successor afterwards.
    ///
    /// The host's source already describes the new scene. The scene is prepared for the kinds of
    /// light that the source has now, and takes no other afterwards.
    ///
    /// # Errors
    /// Refuses a 2D host or a GPU preparation failure, leaving the current scene intact.
    pub async fn replace_scene(
        &mut self,
        mut scene: SyntheticScene,
        interface: Option<crate::sprite::InterfaceConfig>,
    ) -> Result<(), FrameError> {
        // A new scene starts fresh histories under the same display owner.
        scene.root_view = self.active_scene().recipe().root_view;
        let ReplacementInputs {
            capabilities,
            queue,
            extent,
            exposure,
            destination,
            presenter,
            region: _region,
        } = self.begin_replacement()?;
        let prepared_interface = crate::sprite::interface::PreparedInterface::prepare_optional(
            &capabilities,
            queue,
            interface.as_ref(),
        )
        .await?;
        let frame = self.replacement_frame(extent)?;
        scene.view = frame.view;
        let mut gpu = prepare::prepare_3d_transition(
            scene.ray_admission(&capabilities),
            |error| capabilities.rays_failed(error),
            async |selection| {
                prepare::validate_attempt(&capabilities, selection, async || {
                    prepare::prepare_scene(
                        &capabilities,
                        queue,
                        &scene,
                        frame.lighting,
                        exposure,
                        extent,
                        destination,
                        ContributionPasses::default(),
                        crate::timing::ContributionOwners::default(),
                        crate::contribution::EffectGraph::default(),
                        None,
                        selection,
                        prepared_interface
                            .as_deref()
                            .map(crate::sprite::interface::PreparedInterface::inputs),
                    )
                    .await
                })
                .await
            },
        )
        .await?;
        gpu.bind_presenter(presenter)?;
        self.install_replacement(SceneState::new(scene), gpu, prepared_interface);
        Ok(())
    }
}
