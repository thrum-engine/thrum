//! Scene contribution for the chosen weather, from preparation through submission.
use super::{
    CloudView, CostArm, MarchArm, PublishedWeather, Shade, WeatherVolumeReadback, preparation,
    quality::ATTRIBUTION,
};
use crate::Error;
use std::sync::Arc;
use thrum_render::contribution::FeatureCameras as _;
#[cfg(not(target_arch = "wasm32"))]
use thrum_render::contribution::FeatureEffects as _;
use thrum_render::{
    contribution::{
        ContributionFrame, ContributionPasses, EffectGraph, FeatureEntry, SceneSurface,
    },
    runtime::FrameError,
};

impl Shade {
    /// Select a moving convective line for the visible sky, light and Sun path.
    /// The caller sets up the scene with this shade's provider, input and sky overlay.
    ///
    /// When Ground is supplied, use the scene's view volume medium.
    /// The near layer is resolved to 300 metres and tapers away by 500
    /// metres. Author the distant cloud base above the near mist.
    ///
    /// # Errors
    /// Requires a visible sky without a second set of cloud shapes.
    pub fn into_front(self, source: thrum_cloud_model::Front) -> Result<impl FeatureEntry, Error> {
        let sky = self
            .sky
            .filter(|_| self.shapes.is_none())
            .ok_or(Error::Unsupported("weather front requires a dedicated sky"))?;
        crate::layer::front::Sky::new(
            source,
            self.config.seed,
            sky.extent,
            self.input,
            self.ground,
            self.surface_rain,
        )
    }

    /// The arm this frame runs; production unless the knob cycles them.
    fn cost_arm(&self, frame: &ContributionFrame) -> CostArm {
        if matches!(self.attribution(frame), 1 | 2) {
            CostArm::at(frame.time.tick)
        } else {
            CostArm::Production
        }
    }

    /// The march arm this frame runs; production unless the knob is 3.
    fn march_arm(&self, frame: &ContributionFrame) -> MarchArm {
        if self.attribution(frame) == 3 {
            MarchArm::at(frame.time.tick)
        } else {
            MarchArm::Production
        }
    }

    /// Whether every arm traces land in every frame instead of keeping it, so one
    /// binary records the attribution before and after.
    fn land_before(&self, frame: &ContributionFrame) -> bool {
        self.attribution(frame) == 2
    }

    fn attribution(&self, frame: &ContributionFrame) -> i64 {
        if frame.time.capture {
            return 0;
        }
        self.quality
            .knobs()
            .iter()
            .find(|knob| knob.name == ATTRIBUTION)
            .map_or(0, |knob| i64::from(knob.value))
    }
}

impl thrum_render::contribution::RenderFeature for Shade {
    fn settled(&self, still_frames: u32) -> bool {
        // Cover every phase of a four-by-four interleaved trace before
        // leaving the history on screen.
        self.gpu.is_none() || still_frames >= 16
    }
    type ViewState = CloudView;
    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Clouds,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }
    fn create_view(&self, surface: &SceneSurface<'_>) -> Result<CloudView, FrameError> {
        let view = self
            .gpu
            .as_ref()
            .and_then(|gpu| gpu.sky.as_ref())
            .map(|sky| crate::layer::resize::View::create(sky, surface))
            .transpose()?;
        Ok(CloudView { view, gap: 0 })
    }
    fn exchange_view(&mut self, state: &mut Self::ViewState) {
        if let Some(gpu) = &mut self.gpu {
            std::mem::swap(&mut gpu.gap, &mut state.gap);
            if let (Some(sky), Some(view)) = (&mut gpu.sky, &mut state.view) {
                view.exchange(sky);
            }
        }
    }
}

impl thrum_render::contribution::FeatureDraw for Shade {
    fn pass_owners(
        &self,
        pass: thrum_render::timing::ContributedPass,
    ) -> thrum_render::timing::PassOwners {
        use thrum_render::timing::{ContributedPass, PassOwners};
        match pass {
            ContributedPass::Upload
            | ContributedPass::Compute
            | ContributedPass::Effect(_)
            | ContributedPass::AfterOpaque(_) => PassOwners::system("clouds"),
            // It draws in passes of its own, never in the scene's.
            _ => PassOwners::none(),
        }
    }
}
impl thrum_render::contribution::FeatureLate for Shade {
    fn after_opaque_runs(&self, index: usize, frame: &ContributionFrame) -> bool {
        use crate::layer::Late;

        let Some(sky) = self.gpu.as_ref().and_then(|gpu| gpu.sky.as_ref()) else {
            return false;
        };
        let arm = self.cost_arm(frame);
        match sky.late(index) {
            Some(Late::Resolve) => {
                !frame.time.capture && !matches!(arm, CostArm::NoResolve | CostArm::NoCloudPasses)
            }
            Some(Late::Field) => self.valid_recording && sky.field_runs(),
            Some(Late::Hemisphere | Late::Trace | Late::Compose) => arm != CostArm::NoCloudPasses,
            None => false,
        }
    }
    fn encode_after_opaque(
        &mut self,
        index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        if self.valid_recording
            && let Some(gpu) = self.gpu.as_mut()
            && let Some(sky) = &mut gpu.sky
        {
            sky.encode(index, pass, frame, gpu.shapes.as_deref());
        }
    }
    fn encode_after_opaque_readback(&mut self, index: usize, encoder: &mut wgpu::CommandEncoder) {
        if self.valid_recording
            && let Some(sky) = self.gpu.as_mut().and_then(|gpu| gpu.sky.as_mut())
        {
            sky.read_counters(index, encoder);
        }
    }
    fn draw_after_opaque(
        &self,
        index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        if self.valid_recording
            && let Some(sky) = self.gpu.as_ref().and_then(|gpu| gpu.sky.as_ref())
        {
            let field = sky.late(index) == Some(crate::layer::Late::Field);
            let arm = self.cost_arm(frame);
            if field || !matches!(arm, CostArm::NoCompose | CostArm::NoCloudPasses) {
                sky.draw(pass, frame, field);
            }
        }
    }
}
impl thrum_render::contribution::FeaturePicking for Shade {}
impl thrum_render::contribution::FeatureShadows for Shade {}
impl thrum_render::contribution::FeatureCameras for Shade {
    fn needs_render_capacity(&self, extent: [u32; 2]) -> bool {
        (self.ground.is_some() || self.sky_follows_extent)
            && self
                .gpu
                .as_ref()
                .and_then(|gpu| gpu.sky.as_ref())
                .is_some_and(|layer| !layer.has_render_capacity(extent))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn extent_resize_job(
        &self,
        extent: [u32; 2],
        _resize_secondary: bool,
    ) -> Result<Option<thrum_render::contribution::ExtentResizeJob>, FrameError> {
        let Some(gpu) = &self.gpu else {
            return Ok(None);
        };
        let Some(layer) = gpu
            .sky
            .as_ref()
            .filter(|_| self.needs_render_capacity(extent))
        else {
            return Ok(None);
        };
        let device = gpu.device.clone();
        let inputs = layer.resize_inputs(extent);
        let mut graph = self.effect_graph();
        let mut bytes = gpu.resource_bytes(
            None,
            gpu.sun.ground(),
            gpu.sun.mapping(),
            gpu.ground.as_ref().map(|ground| &ground.targets),
        );
        let fixed_layer_bytes = layer.fixed_resource_bytes();
        Ok(Some(Box::new(move |_| {
            let targets = inputs.prepare(&device);
            targets.update_graph(&mut graph);
            bytes.extend(targets.resource_bytes());
            bytes.extend(fixed_layer_bytes);
            Ok(thrum_render::contribution::SecondaryResize::new(
                graph,
                move |shade: &mut Self| {
                    let gpu = shade.gpu.as_mut().expect("cloud resize owner");
                    let layer = gpu.sky.as_mut().expect("cloud layer resize owner");
                    targets.install(layer);
                    let mut mailbox = shade
                        .input
                        .0
                        .lock()
                        .unwrap_or_else(std::sync::PoisonError::into_inner);
                    mailbox.resources = bytes;
                },
            ))
        })))
    }
}
impl thrum_render::contribution::FeatureEffects for Shade {
    fn effect_graph(&self) -> EffectGraph {
        self.gpu.as_ref().map_or_else(EffectGraph::default, |gpu| {
            gpu.declaration(
                self.generation,
                gpu.sky.as_ref(),
                gpu.sun.ground(),
                gpu.sun.mapping(),
                gpu.ground.as_ref().map(|ground| &ground.targets),
            )
        })
    }
    fn effect_runs(&self, index: usize, frame: &ContributionFrame) -> bool {
        let arm = self.cost_arm(frame);
        let all_off = arm == CostArm::NoCloudPasses;
        self.valid_recording
            && self.gpu.as_ref().is_some_and(|gpu| {
                if index == 1 {
                    return !all_off && arm != CostArm::NoVolumeFill && gpu.weather.volume.runs();
                }
                if all_off {
                    return false;
                }
                let index = index - usize::from(index > 1);
                let index = match (&gpu.ground, index) {
                    (Some(ground), 6) => return ground.band_cadence.runs(),
                    (Some(ground), 7) => return ground.medium_cadence.runs(),
                    (Some(_), 8..) => index - 2,
                    _ => index,
                };
                match index {
                    0 => arm != CostArm::HeldWeatherMap && gpu.weather.runs(),
                    6 if gpu
                        .sky
                        .as_ref()
                        .is_some_and(crate::layer::Layer::has_overlay) =>
                    {
                        gpu.sky
                            .as_ref()
                            .is_some_and(crate::layer::Layer::overlay_runs)
                    }
                    6 | 7 => gpu
                        .placed_map
                        .as_ref()
                        .is_some_and(crate::shapes::map::ShapeMap::runs),
                    _ => arm != CostArm::HeldSunPath && gpu.sun.runs(index - 1),
                }
            })
    }
    fn encode_effect(
        &mut self,
        index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        if self.valid_recording
            && let Some(gpu) = &self.gpu
        {
            if index == 1 {
                return gpu.weather.volume.encode(pass);
            }
            let index = index - usize::from(index > 1);
            let index = match (&gpu.ground, index) {
                (Some(ground), 6) => return ground.targets.band.encode(pass),
                (Some(ground), 7) => {
                    return ground.targets.medium.encode(
                        pass,
                        frame.exposure_side,
                        gpu.shapes.as_deref(),
                    );
                }
                (Some(_), 8..) => index - 2,
                _ => index,
            };
            match index {
                0 => gpu.weather.encode_map(pass),
                6 if gpu
                    .sky
                    .as_ref()
                    .is_some_and(crate::layer::Layer::has_overlay) =>
                {
                    if let Some(sky) = &gpu.sky {
                        sky.encode_overlay(pass, gpu.shapes.as_deref());
                    }
                }
                6 | 7 => {
                    if let (Some(map), Some(shapes)) = (&gpu.placed_map, &gpu.shapes) {
                        map.encode(shapes, pass);
                    }
                }
                _ => gpu
                    .sun
                    .encode_with_shapes(index - 1, pass, gpu.shapes.as_deref()),
            }
        }
    }
}
impl FeatureEntry for Shade {
    fn memory(&self) -> Vec<thrum_render::memory::MemoryHeld> {
        let Some(gpu) = &self.gpu else {
            return Vec::new();
        };
        let mut held = thrum_render::memory::MemoryTally::default();
        gpu.weather.tally(&mut held);
        gpu.sun.tally(&mut held);
        if let Some(sky) = &gpu.sky {
            sky.tally(&mut held);
        }
        if let Some(shapes) = &gpu.shapes {
            for (_, bytes) in shapes.resource_bytes() {
                held.bytes("placed clouds", bytes);
            }
        }
        vec![held.finish(
            "clouds",
            Some("ground mist and small tables are not counted"),
        )]
    }
    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<thrum_render::contribution::ContributionCandidate, FrameError> {
        let mut staged = self.stage(surface)?;
        let graph = staged.graph(self);
        let initialization = std::mem::take(&mut staged.initialization);
        Ok(thrum_render::contribution::ContributionCandidate::new(
            self.passes(),
            graph,
            move |shade: &mut Self| staged.install(shade),
        )
        .with_initialization(initialization))
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        let target = surface
            .sun_path_target()
            .ok_or(preparation::MISSING_TARGET)?;
        if let Some(gpu) = &self.gpu
            && self.generation == surface.generation
            && gpu.sun.ground() == &target.0
            && gpu.sun.mapping() == &target.1
            && surface
                .render_capacity
                .is_none_or(|extent| !self.needs_render_capacity(extent))
            && gpu.ground.as_ref().is_none_or(|ground| {
                surface.view_volume_medium_target().is_some_and(|target| {
                    ground.targets.medium.target.coefficients == target.coefficients
                }) && surface
                    .ground_band_target()
                    .is_some_and(|(texture, mapping)| {
                        ground.targets.band.texture == texture
                            && ground.targets.band.mapping == mapping
                    })
            })
        {
            return Ok(());
        }
        let mut staged = self.stage(surface)?;
        if !staged.initialization.is_empty() {
            let _submitted = surface
                .device
                .initialize(surface.queue, std::mem::take(&mut staged.initialization));
        }
        staged.install(self);
        Ok(())
    }
    fn encode_upload(&mut self, _encoder: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        self.valid_recording = false;
        let arm = self.cost_arm(frame);
        let land_before = self.land_before(frame);
        let march = self.march_arm(frame);
        let Some(gpu) = &mut self.gpu else {
            return;
        };
        let Some((
            PublishedWeather {
                gap,
                state,
                surface,
            },
            field_overlay,
        )) = self.input.frame_input()
        else {
            gpu.sun.disable(&gpu.queue);
            self.dropped += 1;
            return;
        };
        let Some(state) = state else {
            gpu.sun.disable(&gpu.queue);
            if gap == 0 {
                self.dropped += 1;
            }
            return;
        };
        let Some(environment) = frame.environment else {
            gpu.sun.disable(&gpu.queue);
            self.dropped += 1;
            return;
        };
        if state.tick() != frame.time.tick {
            gpu.sun.disable(&gpu.queue);
            self.dropped += 1;
            return;
        }
        let mut selected = *frame;
        if gap != gpu.gap {
            // A capture cannot borrow the previous scene's history while waiting for a tick.
            if frame.time.capture {
                gpu.sun.disable(&gpu.queue);
                return;
            }
            selected.history_reset = true;
            gpu.weather.rebuild(self.generation, gap.wrapping_add(1));
            gpu.sun.invalidate();
            if let Some(sky) = &mut gpu.sky {
                sky.invalidate();
            }
            gpu.gap = gap;
        }
        let frame = &selected;
        let camera = [f64::from(frame.camera[0]), f64::from(frame.camera[2])];
        if frame.history_reset && !frame.time.capture {
            gpu.weather.volume.invalidate();
        }
        let weather = gpu.weather.upload(&gpu.queue, frame.time, &state, camera);
        let result = weather.and_then(|()| {
            if let (Some(shapes), Some(map)) = (&mut gpu.shapes, &mut gpu.placed_map) {
                let (_, kind) = gpu.weather.density_data(&state);
                let instance_bytes = shapes.upload(
                    &gpu.queue,
                    frame.generation,
                    &state,
                    kind,
                    &gpu.weather,
                    camera,
                )?;
                map.upload(&gpu.queue, &gpu.weather, instance_bytes);
                gpu.recorded_placed_state = Some(Arc::clone(&state));
            }
            gpu.sun.upload_with_shapes(
                &gpu.queue,
                &gpu.weather,
                frame.time,
                &state,
                camera,
                environment.true_sun.toward_sun,
                frame.history_reset,
                gpu.shapes.as_deref(),
                gpu.placed_map
                    .as_ref()
                    .is_some_and(crate::shapes::map::ShapeMap::runs),
            )?;
            if let Some(ground) = &mut gpu.ground {
                let travel = state.display_travel(
                    f64::from(frame.time.display_phase),
                    frame.time.tick_duration.as_secs_f64(),
                    frame.history_reset,
                );
                let surface_changed = if let Some(surface) = surface {
                    ground.field.update_surface(&gpu.queue, surface)?
                } else {
                    false
                };
                if surface_changed && let Some(sky) = &mut gpu.sky {
                    sky.invalidate_ground();
                }
                ground.field.set_upper_heights(gpu.sun.frame_heights);
                ground
                    .field
                    .set_sun_angular_radius(environment.true_sun.angular_radius_radians);
                ground.field.upload(&gpu.queue, &state, travel);
                ground
                    .phases
                    .upload(&gpu.queue, environment.true_sun.angular_radius_radians)?;
                let anchor = crate::ground::band::Band::anchor(camera, travel);
                let reset_ground = frame.history_reset || surface_changed;
                if ground.band_cadence.plan(anchor, reset_ground) {
                    ground
                        .targets
                        .band
                        .upload(&gpu.queue, camera, travel, ground.field.heights());
                }
                ground.medium_cadence.plan(
                    crate::ground::products::MediumView::new(frame),
                    reset_ground,
                );
                if ground.targets.medium.sky_params.is_some() {
                    ground
                        .targets
                        .medium
                        .lighting
                        .upload(&gpu.queue, environment.true_sun.angular_radius_radians)?;
                }
            }
            Ok(())
        });
        if result.is_err() {
            gpu.sun.disable(&gpu.queue);
            self.dropped += 1;
        } else {
            self.valid_recording = true;
            if let Some(sky) = &mut gpu.sky
                && sky
                    .set_cost_arm(arm, land_before)
                    .set_march_arm(march)
                    .upload(
                        &gpu.weather,
                        &state,
                        frame,
                        gpu.shapes.as_deref(),
                        field_overlay,
                    )
                    .is_err()
            {
                self.valid_recording = false;
                self.dropped += 1;
            }
            if self.valid_recording {
                self.last_upload_bytes = gpu.weather.fill_work().1
                    + gpu.weather.volume.fill_work().1
                    + gpu.weather.volume.view_upload_bytes()
                    + if gpu.sky.is_some() {
                        crate::layer::Layer::upload_bytes()
                    } else {
                        0
                    };
            }
        }
    }
    fn submitted(&mut self, history_advanced: bool) {
        if self.valid_recording
            && let Some(gpu) = &mut self.gpu
        {
            if let Ok(mut input) = self.input.0.lock() {
                let volume = &gpu.weather.volume;
                // The reader the shaders were handed, not the selection alone.
                let walks = volume.reader_word() == 1;
                let words = volume.fill_work().0;
                let coarse = volume.coarse_record();
                let record = &mut input.heaped;
                record.walks = walks;
                if walks {
                    record.walk_frames += 1;
                } else {
                    record.sparse_frames += 1;
                }
                record.fill_words += words;
                record.fill_words_peak = record.fill_words_peak.max(words);
                if let Some(coarse) = coarse {
                    record.bricks_filled += u64::from(coarse.filled);
                    record.bricks_filled_peak = record.bricks_filled_peak.max(coarse.filled);
                    record.missing_peak = record.missing_peak.max(coarse.missing);
                }
                record.coarse = coarse;
            }
            if let Ok(mut input) = self.input.0.lock()
                && input.cost_work.is_some()
            {
                input.cost_work = Some([
                    (crate::weather::PASS, gpu.weather.fill_work().0),
                    (
                        crate::weather_volume::PASS,
                        gpu.weather.volume.fill_work().0,
                    ),
                    (crate::sun_path::PATH_PASSES[0], gpu.sun.work(0)),
                    (crate::sun_path::PATH_PASSES[1], gpu.sun.work(1)),
                    (crate::sun_path::PATH_PASSES[2], gpu.sun.work(2)),
                    (crate::sun_path::GROUND_PASS, gpu.sun.work(3)),
                    (crate::sun_path::FAR_PASS, gpu.sun.work(4)),
                ]);
            }
            gpu.weather.submitted();
            gpu.sun.submitted();
            if let Some(ground) = &mut gpu.ground {
                ground.band_cadence.submitted();
                ground.medium_cadence.submitted();
            }
            if let Some(sky) = &mut gpu.sky {
                sky.submitted();
                sky.overlay_submitted();
                if let Ok(mut input) = self.input.0.lock() {
                    input.light = sky.light_record();
                }
            }
            let shapes_report = gpu.shapes.as_mut().map(|shapes| {
                let mut report = shapes.submitted(history_advanced);
                if let Some(map) = &mut gpu.placed_map {
                    map.submitted(&mut report);
                }
                report
            });
            if (cfg!(target_arch = "wasm32") || gpu.sky.is_some() || gpu.shapes.is_some())
                && let Ok(mut input) = self.input.0.lock()
            {
                if let Some(sky) = &gpu.sky {
                    input.sky = Some(sky.products(self.last_upload_bytes));
                    let volume = gpu.weather.volume();
                    input.weather_volume = Some(WeatherVolumeReadback {
                        profiles: volume.profiles().clone(),
                        view: volume.view_data().clone(),
                        anchor: volume.anchor,
                        keys: volume.published_keys(),
                    });
                }
                if let Some(shapes) = &gpu.shapes {
                    input.shapes = shapes_report;
                    input.shape_resources = shapes.resource_bytes();
                }
                if let (Some(map), Some(state)) =
                    (&gpu.placed_map, gpu.recorded_placed_state.take())
                {
                    input.placed_map = Some((map.texture.clone(), gpu.weather.origins()[0], state));
                }
                #[cfg(target_arch = "wasm32")]
                {
                    let super::Mailbox {
                        observation, sky, ..
                    } = &mut *input;
                    observation.observe(
                        gpu,
                        sky.as_ref(),
                        self.generation,
                        self.input
                            .1
                            .0
                            .lock()
                            .ok()
                            .and_then(|weather| weather.state.clone()),
                    );
                }
            }
        }
    }
}
