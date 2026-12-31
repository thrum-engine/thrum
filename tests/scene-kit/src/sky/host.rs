//! Cooked scene setup and `thrum_app::Game` implementation for [`FixtureScene`].

use super::*;

impl FixtureScene {
    /// Draw cooked meshes from the store named by `THRUM_ASSET_STORE` ([`STORE_VARIABLE`]),
    /// which `./dev scene <folder>` cooks from the folder's `assets/` and keeps cooking as
    /// they change. The window logs each newly drawn generation; a capture waits for the first.
    /// When `THRUM_MATERIAL` ([`MATERIAL_VARIABLE`]) names a WGSL material hook, it is loaded
    /// with the window and reloaded on `L`; a hook that fails to compile is explained by file and
    /// line while the previous material keeps drawing.
    ///
    /// # Errors
    /// The variable is unset or names a store nothing was cooked into, or a placement's
    /// transform is not rigid with one uniform scale; each message says what to do.
    pub fn with_meshes(self, meshes: Vec<MeshPlacement>) -> Result<Self, CookedSetupError> {
        self.with_meshes_and_material(meshes, None)
    }

    /// Draw cooked meshes with an optional initial WGSL material hook on both platforms.
    /// The native file watcher can replace this initial hook when a material file is configured.
    ///
    /// # Errors
    /// Returns the same asset and placement errors as [Self::with_meshes].
    pub fn with_meshes_and_material(
        self,
        meshes: Vec<MeshPlacement>,
        initial: Option<(&str, &str)>,
    ) -> Result<Self, CookedSetupError> {
        self.with_meshes_and_texture_lease(meshes, initial, &[])
            .map(|(game, _)| game)
    }

    /// Draw cooked meshes and lend named 2D textures from the same publication.
    /// # Errors
    /// Returns the same asset and placement errors as [Self::with_meshes].
    pub fn with_meshes_and_texture_lease(
        self,
        meshes: Vec<MeshPlacement>,
        initial: Option<(&str, &str)>,
        textures: &[&str],
    ) -> Result<(Self, thrum_asset_gpu::ProductLease), CookedSetupError> {
        let (game, lease, _) = self.with_cooked_draws(meshes, initial, |config| {
            config.leased = textures
                .iter()
                .map(|name| thrum_asset_gpu::LeaseRequest {
                    name: (*name).into(),
                    dimension: wgpu::TextureDimension::D2,
                })
                .collect();
        })?;
        Ok((game, lease))
    }

    /// Draw cooked meshes with an optional initial WGSL material hook, after `configure`
    /// adjusts the cooked settings, for example to add selectable surfaces
    /// ([`CookedConfig::mesh_lods`]) or request a draw path. Returns the shared observations.
    ///
    /// # Errors
    /// Returns the same asset and placement errors as [Self::with_meshes].
    pub fn with_cooked_scene(
        self,
        meshes: Vec<MeshPlacement>,
        initial: Option<(&str, &str)>,
        configure: impl FnOnce(&mut CookedConfig),
    ) -> Result<(Self, Arc<Mutex<CookedStats>>), CookedSetupError> {
        let (game, _, stats) = self.with_cooked_draws(meshes, initial, configure)?;
        Ok((game, stats))
    }

    /// Draw skinned and static meshes from one cooked publication. The animation observations
    /// are available to proof scenes without inspecting the host's internal buffers.
    ///
    /// # Errors
    /// Returns the same asset and placement errors as [Self::with_meshes].
    pub fn with_skinned_meshes(
        self,
        meshes: Vec<MeshPlacement>,
        skins: Vec<SkinnedPlacement>,
        isolate_skin_draw: bool,
    ) -> Result<(Self, Arc<Mutex<CookedStats>>), CookedSetupError> {
        self.with_skinned_meshes_request(
            meshes,
            skins,
            isolate_skin_draw,
            thrum_asset_gpu::SkinningRequest::Auto,
        )
    }

    /// Draw skinned and static meshes with an explicit skinning path request.
    ///
    /// # Errors
    /// Returns the same asset and placement errors as [Self::with_meshes].
    pub fn with_skinned_meshes_request(
        self,
        meshes: Vec<MeshPlacement>,
        skins: Vec<SkinnedPlacement>,
        isolate_skin_draw: bool,
        skinning: thrum_asset_gpu::SkinningRequest,
    ) -> Result<(Self, Arc<Mutex<CookedStats>>), CookedSetupError> {
        let (game, _, stats) = self.with_cooked_draws(meshes, None, |config| {
            config.skinned = skins;
            config.skinning = skinning;
            config.isolate_skin_draw = isolate_skin_draw;
        })?;
        Ok((game, stats))
    }

    fn with_cooked_draws(
        self,
        meshes: Vec<MeshPlacement>,
        initial: Option<(&str, &str)>,
        configure: impl FnOnce(&mut CookedConfig),
    ) -> Result<(Self, thrum_asset_gpu::ProductLease, Arc<Mutex<CookedStats>>), CookedSetupError>
    {
        #[cfg(not(target_arch = "wasm32"))]
        let source: thrum_asset_gpu::CookedSource = cooked_store(self.files.store.clone())
            .map_err(CookedSetupError::Store)?
            .into();
        #[cfg(target_arch = "wasm32")]
        let source = thrum_asset_gpu::CookedSource::Remote(
            browser::feed().map_err(CookedSetupError::Store)?,
        );
        let names = meshes
            .iter()
            .map(|mesh| {
                if mesh.texture.is_empty() {
                    format!("model {} with its own materials", mesh.mesh)
                } else {
                    format!("mesh {} with texture {}", mesh.mesh, mesh.texture)
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let status_names = names.clone();
        let mut config = CookedConfig::new(source, meshes);
        configure(&mut config);
        let assets = CookedAssets::new(config).map_err(CookedSetupError::Placement)?;
        let lease = assets.lease();
        let stats = assets.stats();
        let material = assets.material();
        // Every target reports Loading until the initial hook is accepted, so a capture or
        // proof that waits for Drawn sees the scene's material, never the built-in one.
        let mut initial_material = initial.is_some().then_some(material.clone());
        let mut material_error = None;
        if let Some((name, source)) = initial {
            material.request(MaterialHook {
                name: name.into(),
                source: source.into(),
            });
        }
        let kept = Arc::clone(&stats);
        let observation = Arc::clone(&stats);
        #[cfg(all(target_arch = "wasm32", feature = "browser-capture"))]
        let capture_stats = Arc::clone(&stats);
        let mut shown = 0;
        let mut game =
            self.with_contribution(Box::new(assets), move || match cooked_status(&stats) {
                ContentStatus::Failed(error) => ContentStatus::Failed(format!(
                    "{status_names}: {error}; fix the asset and save again"
                )),
                status => {
                    if let Some(error) = &material_error {
                        return ContentStatus::Failed(String::clone(error));
                    }
                    if let Some(material) = &initial_material {
                        for outcome in material.take_outcomes() {
                            if !matches!(outcome, MaterialOutcome::Promoted { .. }) {
                                let error = outcome.to_string();
                                material_error = Some(error.clone());
                                return ContentStatus::Failed(error);
                            }
                        }
                        if material.accepted().is_none() {
                            return ContentStatus::Loading;
                        }
                        initial_material = None;
                    }
                    status
                }
            });
        #[cfg(all(target_arch = "wasm32", feature = "browser-capture"))]
        {
            game.cooked_stats = Some(capture_stats);
        }
        game.kept = Some(Box::new(move || {
            kept.lock()
                .map_or_else(|_| Vec::new(), |stats| {
                    kept_errors(&stats, &mut shown)
                        .into_iter()
                        .map(|(generation, error)| {
                            (generation, format!("{names}: {error}; restore the named asset under assets/ and save again"))
                        })
                        .collect()
                })
        }));
        #[cfg(target_arch = "wasm32")]
        return Ok((game, lease, observation));
        #[cfg(not(target_arch = "wasm32"))]
        {
            let Some(path) = game.files.material.clone() else {
                return Ok((game, lease, observation));
            };
            let reload = material.clone();
            #[cfg(target_os = "macos")]
            let watched = path.clone();
            let report = move || {
                material
                    .take_outcomes()
                    .iter()
                    .map(material_drawn)
                    .collect()
            };
            let game = game.with_reload(
                move || {
                    reload.request(MaterialHook::read(&path).map_err(ReloadError::Material)?);
                    Ok(())
                },
                report,
            );
            #[cfg(target_os = "macos")]
            let game = {
                let mut game = game;
                game.reload_files = vec![watched];
                game
            };
            Ok((game, lease, observation))
        }
    }

    /// Draw an engine contribution lit by the sky. `status` reports its progress: the window
    /// logs each change, and a capture waits until it is drawn. [`Self::with_meshes`] does this
    /// for cooked meshes.
    #[must_use]
    pub fn with_contribution(
        mut self,
        contribution: Box<dyn FeatureEntry>,
        mut status: impl FnMut() -> ContentStatus + 'static,
    ) -> Self {
        self.contribution = Some(match self.contribution.take() {
            Some(existing) => Box::new(thrum_render::contribution::FeatureTable::new(vec![
                existing,
                contribution,
            ])),
            None => contribution,
        });
        self.status = Some(match self.status.take() {
            Some(mut existing) => Box::new(move || match (existing(), status()) {
                (ContentStatus::Failed(error), _) | (_, ContentStatus::Failed(error)) => {
                    ContentStatus::Failed(error)
                }
                (ContentStatus::Loading, _) | (_, ContentStatus::Loading) => ContentStatus::Loading,
                (ContentStatus::Drawn(a), ContentStatus::Drawn(b)) => {
                    ContentStatus::Drawn(a.max(b))
                }
            }),
            None => Box::new(status),
        });
        self
    }

    /// Reload a game file when the window opens and on `L`, after the parameter file: `reload`
    /// starts it (an error is shown and nothing changes), and `report`, polled every frame,
    /// returns what became of earlier reloads, problems as errors. A capture reloads once and
    /// waits for the first report, refusing a problem.
    #[must_use]
    pub fn with_reload(
        mut self,
        reload: impl FnMut() -> Result<(), ReloadError> + 'static,
        report: impl FnMut() -> Vec<Result<String, ReloadError>> + 'static,
    ) -> Self {
        self.reload = Some((Box::new(reload), Box::new(report)));
        self
    }

    /// Show what became of earlier reloads.
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    fn poll_reload(&mut self) {
        if let Some((_, report)) = self.reload.as_mut() {
            for line in report() {
                #[cfg(all(feature = "dev-link", target_os = "macos"))]
                {
                    self.outcomes.reloaded = Some(match &line {
                        Ok(_) => Ok(()),
                        Err(error) => Err(error.to_string()),
                    });
                }
                match line {
                    Ok(line) => eprintln!("{}: {line}", self.name),
                    Err(error) => eprintln!("{}: {error}", self.name),
                }
            }
        }
    }

    /// Run the update and return the sky if it changed since it was last sent.
    #[cfg(any(test, target_os = "macos", target_arch = "wasm32"))]
    pub(super) fn update(&mut self) -> SkyEdits {
        let mut sky = self.sky;
        (self.update)(&self.controls, &mut sky);
        if let Err(error) = sky.check() {
            if self.refused.as_ref() != Some(&error) {
                eprintln!(
                    "{}: sky refused: {error}; keeping the previous sky",
                    self.name
                );
                self.refused = Some(error);
            }
            return SkyEdits::default();
        }
        self.refused = None;
        self.sky = sky;
        let edits = (self.sent != Some(sky)).then_some(sky);
        self.sent = Some(sky);
        let control = self.render_control.map(|id| match self.controls.value(id) {
            Value::Number(value) => *value,
            _ => unreachable!("registered numeric render control"),
        });
        let control_edit = control
            .filter(|value| Some(value.to_bits()) != self.render_control_value.map(f32::to_bits));
        self.render_control_value = control;
        let snapshot = self
            .scene_controls
            .as_mut()
            .and_then(|source| source.accept(&self.controls));
        let effects_edit = self.drive_effects();
        SkyEdits(edits, control_edit, snapshot, effects_edit)
    }

    /// Run the camera effects driver and return its value if it is accepted and new.
    #[cfg(any(test, target_os = "macos", target_arch = "wasm32"))]
    fn drive_effects(&mut self) -> Option<CameraEffects> {
        let candidate = self.camera_effects_driver.as_mut()?(&self.controls);
        if let Err(error) = camera_chain::check_effects(self.look.camera_chain, candidate) {
            let error = error.to_string();
            if self.refused_effects.as_ref() != Some(&error) {
                eprintln!(
                    "{}: camera effects refused: {error}; keeping the previous effects",
                    self.name
                );
                self.refused_effects = Some(error);
            }
            return None;
        }
        self.refused_effects = None;
        (candidate != self.look.camera_effects).then(|| {
            self.look.camera_effects = candidate;
            candidate
        })
    }

    /// Latest content status polled by the native or browser shell.
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    pub fn content_status(&self) -> Option<&ContentStatus> {
        self.shown_status.as_ref()
    }

    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    fn publish_readouts(&mut self) {
        if let Some(publish) = self.readouts.as_mut() {
            publish(&mut self.controls);
        }
    }

    /// Poll the content probe and log a change. Offscreen callers can wait
    /// for the first cooked generation before recording a capture or timing.
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    pub fn poll_status(&mut self) -> Option<ContentStatus> {
        #[cfg(target_os = "macos")]
        self.publish_readouts();
        let status = (self.status.as_mut()?)();
        if self.shown_status.as_ref() != Some(&status) {
            match &status {
                ContentStatus::Loading => {}
                ContentStatus::Drawn(generation) => {
                    #[cfg(all(feature = "dev-link", target_os = "macos"))]
                    self.outcomes.content_drawn();
                    eprintln!("{}: content generation {generation} drawn", self.name);
                }
                ContentStatus::Failed(error) => {
                    eprintln!("{}: content failed: {error}", self.name);
                }
            }
            self.shown_status = Some(status.clone());
        }
        Some(status)
    }

    /// Poll for content failures after the first draw and log each once: the loader refused a
    /// newer generation and the returned one keeps drawing.
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    pub(super) fn poll_kept(&mut self) -> Vec<(u64, String)> {
        let Some(kept) = self.kept.as_mut() else {
            return Vec::new();
        };
        let kept = kept();
        for (generation, error) in &kept {
            #[cfg(all(feature = "dev-link", target_os = "macos"))]
            self.outcomes.refuse_content(error);
            eprintln!(
                "{}: content generation {generation} kept: {error}",
                self.name
            );
        }
        kept
    }

    /// Prepare the still scene on `capabilities`' device, with the contribution attached.
    #[cfg(any(test, target_os = "macos", target_arch = "wasm32"))]
    pub(super) async fn build_host(
        &mut self,
        capabilities: &DeviceContext,
        queue: &wgpu::Queue,
        config: FrameConfig,
    ) -> Result<RenderWorld<StillWorld, SkyScene>, GameError> {
        drop(self.update());
        self.sky.check().map_err(GameError::InvalidScene)?;
        let render_control = self.render_control_update.take().and_then(|mut update| {
            let value = self.render_control_value?;
            (update.0)(value, &self.sky);
            Some((value, update))
        });
        let scene_controls = self.scene_controls.as_mut().and_then(|source| {
            let mut sink = source.sink.take()?;
            if let Some(snapshot) = &source.accepted {
                sink.apply(snapshot, &self.sky);
            }
            Some(sink)
        });
        let world = self.take_world();
        let mut look = self.look;
        // The slab is the land. A look without a ground keeps the planet's own grey under it.
        look.ground = look.ground.map(|land| self.ground.unwrap_or(land));
        ambient::check(look.ambient_occlusion)?;
        global_illumination::check(look.global_illumination)?;
        let mut scene = ground_scene(self.ground, &self.local_lights)?;
        look.request(&mut scene)
            .map_err(|error| GameError::InvalidScene(error.to_string()))?;
        scene.star_catalogue = self.stars.as_ref().map(|stars| stars.catalogue);
        scene.sky_overlay = self.sky_overlay.is_some();
        scene.sun_optical_depth.clone_from(&self.sun_optical_depth);
        scene.wetness.clone_from(&self.wetness);
        scene.sun_path = self.sun_path;
        let reconstruction = look.sampling.reconstruction(capabilities);
        let mut host = RenderWorld::new(
            capabilities,
            queue,
            config,
            world,
            SkyScene {
                sky: self.sky,
                stars: self.stars.take(),
                presentation_aerosol: self.presentation_aerosol.take(),
                presentation_sky: self.presentation_sky.take(),
                render_control,
                scene_controls,
                meter_medium: self.meter_medium.take(),
                ground: self.ground.is_some(),
                nightglow: self.nightglow,
                sky_overlay: self.sky_overlay,
                overcast: self.overcast,
                look,
                reconstruction,
                overlay: self.overlay,
            },
            scene,
            FALLBACK_EXPOSURE,
        )
        .await?;
        if let Some(contribution) = self.contribution.take() {
            host.set_scene_contribution(contribution)?;
        }
        self.look_observer.prepared(host.resolved_look());
        self.ambient_observer
            .prepared(host.ambient_occlusion_selection());
        self.global_illumination_observer
            .prepared(host.global_illumination_selection());
        self.camera_chain_observer
            .prepared(host.camera_chain_selection());
        self.reflections_observer
            .prepared(host.reflections_selection());
        device_picture::govern(&look, reconstruction, &mut host)?;
        Ok(host)
    }
}

#[cfg(any(target_os = "macos", target_arch = "wasm32"))]
impl Game for FixtureScene {
    fn host_app(&self) -> thrum_app::HostApp {
        thrum_app::HostApp {
            scene: thrum_render::runtime::SceneKind::ThreeD,
            hardware: self.look.hardware_requests().to_vec(),
            prefer_apple_tile_with: self.look.prefer_apple_tile_with().to_vec(),
            supports_edr: false,
        }
    }

    type World = StillWorld;
    type Scene = SkyScene;
    type Edits = SkyEdits;
    type Readback = ();

    fn observe_frame(&mut self, sample: &thrum_render::runtime::FrameSample) {
        self.ambient_observer.completed(sample);
    }

    async fn prepare<'a>(
        &'a mut self,
        gpu: Gpu<'a>,
        _world_advanced: Box<dyn Fn() + Send>,
    ) -> Result<Prepared<StillWorld, SkyScene>, GameError> {
        let host = self
            .build_host(
                gpu.capabilities,
                gpu.queue,
                FrameConfig {
                    render_extent: gpu.surface.extent,
                    surface: Some(gpu.surface),
                },
            )
            .await?;
        eprintln!("{}: {}", self.name, host.resolved_look());
        if let Some(why) = host.device_capabilities().take_ray_failure() {
            eprintln!("{}: no rays: {why}", self.name);
        }
        let prepared = Prepared::inline(host);
        #[cfg(target_os = "macos")]
        let prepared = Prepared {
            origin: Some(Instant::now()),
            ..prepared
        };
        Ok(prepared)
    }

    #[cfg(target_arch = "wasm32")]
    fn content_drawn(&mut self) -> Result<bool, GameError> {
        match self.poll_status() {
            None | Some(ContentStatus::Drawn(_)) => Ok(true),
            Some(ContentStatus::Loading) => Ok(false),
            Some(ContentStatus::Failed(error)) => Err(GameError::Rejected(error)),
        }
    }

    fn controls(&self) -> &Controls {
        &self.controls
    }

    fn controls_mut(&mut self) -> &mut Controls {
        &mut self.controls
    }

    fn take_edits(&mut self) -> (SkyEdits, Option<bool>) {
        (self.update(), None)
    }

    fn frame_edits(&mut self) -> SkyEdits {
        #[cfg(target_os = "macos")]
        {
            drop(self.poll_status());
            drop(self.poll_kept());
        }
        // The browser report consumes the same content outcomes for the live page. A release
        // page asks for no report, so the readouts are published here for both.
        #[cfg(target_arch = "wasm32")]
        self.publish_readouts();
        self.poll_reload();
        self.update()
    }

    fn reload(&mut self) {
        #[cfg(all(feature = "dev-link", target_os = "macos"))]
        {
            self.outcomes.reloaded = None;
        }
        if let Some((reload, _)) = self.reload.as_mut()
            && let Err(error) = reload()
        {
            #[cfg(all(feature = "dev-link", target_os = "macos"))]
            {
                self.outcomes.reloaded = Some(Err(error.to_string()));
            }
            eprintln!(
                "{}: {error}; nothing changed (fix it and save, or press L)",
                self.name
            );
        }
    }

    #[cfg(target_os = "macos")]
    fn reload_files(&self) -> Vec<PathBuf> {
        self.reload_files.clone()
    }

    fn replay(&self) -> SkyEdits {
        let snapshot = self
            .scene_controls
            .as_ref()
            .and_then(|source| source.accepted.clone());
        SkyEdits(
            Some(self.sky),
            self.render_control_value,
            snapshot,
            Some(self.look.camera_effects),
        )
    }

    fn apply(
        host: &mut RenderWorld<StillWorld, SkyScene>,
        edits: SkyEdits,
    ) -> Result<(), GameError> {
        if let Some(sky) = edits.0
            && host.source().sky != sky
        {
            if sky.temporal_inputs && !host.source().sky.camera.cuts_to(&sky.camera) {
                host.continuous_source_mut().sky = sky;
            } else {
                host.source_mut().sky = sky;
            }
        }
        if let Some(effects) = edits.3
            && host.source().look.camera_effects != effects
        {
            host.continuous_source_mut().look.camera_effects = effects;
        }
        if !edits.no_changes() {
            let source = host.continuous_source_mut();
            if let (Some(snapshot), Some(sink)) = (&edits.2, &mut source.scene_controls) {
                sink.apply(snapshot, &source.sky);
            }
            if let Some((value, update)) = &mut source.render_control {
                *value = edits.1.unwrap_or(*value);
                (update.0)(*value, &source.sky);
            }
        }
        Ok(())
    }

    fn readback(_host: &RenderWorld<StillWorld, SkyScene>) {}

    fn observe(&mut self, (): ()) {}
}

