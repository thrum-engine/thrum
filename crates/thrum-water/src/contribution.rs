//! `thrum_render::contribution` trait implementations for [`Water`].

use super::{
    ContributionFrame, ContributionPasses, EffectGraph, FeatureEntry, FieldOverlay, FoamSource,
    Ordering, OverlaySelection, QualityError, QualityInvalidation, QualityKnob, QualitySettings,
    RiverInspection, SceneSurface, ViewHistory, Water, WaterCameraReport, WaterDrawKey,
    WaterPassKey, WaterViewState, caustics, column, crest, display_seconds, falls, flow, foam,
    interaction, map_gpu, optics, overlay, prepare, quality, query, rain, records, reference_row,
    surf, underwater, wave_quality,
};

impl thrum_render::contribution::RenderFeature for Water {
    type ViewState = WaterViewState;
    fn settled(&self, still_frames: u32) -> bool {
        // Both reflection histories must contain the same endpoint. An
        // admitted or draining film on the camera has its own longer clock.
        still_frames >= 2
            && self
                .prepared
                .as_ref()
                .and_then(|gpu| gpu.glass.as_ref())
                .is_none_or(underwater::glass::Glass::settled)
    }
    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Water,
            shadows: ShadowCapability::None,
            views: ViewSupport::Producer,
            ray_instances: false,
        }
    }
    fn create_view(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<WaterViewState, thrum_render::runtime::FrameError> {
        let environment = self
            .prepared
            .as_ref()
            .map(|world| surface.camera_environment(&world.environment))
            .transpose()?;
        Ok(WaterViewState {
            environment,
            images: prepare::camera::Images::default(),
            history: ViewHistory::default(),
        })
    }
    fn exchange_view(&mut self, state: &mut WaterViewState) {
        if let (Some(world), Some(env)) = (&mut self.prepared, &mut state.environment) {
            std::mem::swap(&mut world.environment, env);
        }
        if let Some(world) = &mut self.prepared
            && state.images.exchange(world)
        {
            state.history = ViewHistory::default();
        }
        std::mem::swap(&mut self.history, &mut state.history);
    }
}

impl thrum_render::contribution::FeatureDraw for Water {
    fn pass_owners(
        &self,
        pass: thrum_render::timing::ContributedPass,
    ) -> thrum_render::timing::PassOwners {
        use thrum_render::timing::{ContributedPass, PassOwners};
        match pass {
            ContributedPass::Upload
            | ContributedPass::Compute
            | ContributedPass::Effect(_)
            | ContributedPass::AfterOpaque(_) => PassOwners::system("water"),
            // It draws in passes of its own, never in the scene's.
            _ => PassOwners::none(),
        }
    }
}
impl thrum_render::contribution::FeatureLate for Water {
    fn draw_after_opaque(
        &self,
        index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        if let Some(p) = &self.prepared {
            let Some(key) = p.roster.draw(index) else {
                return;
            };
            let film = match key {
                WaterDrawKey::DrawGlass => return p.glass.as_ref().expect("glass").draw(pass),
                WaterDrawKey::LensCompare => {
                    let under = p.underwater.as_ref().expect("lens medium pipeline");
                    pass.set_pipeline(&under.lens_medium);
                    pass.set_bind_group(
                        2,
                        p.environment
                            .group(frame.exposure_side)
                            .expect("exposure side"),
                        &[],
                    );
                    pass.set_bind_group(3, p.render_group(), &[]);
                    let header = p.lens_cut.as_ref().expect("prepared lens").output();
                    pass.set_vertex_buffer(0, header.slice(8..16));
                    pass.draw(0..3, 0..1);
                    return;
                }
                WaterDrawKey::Spray => {
                    let crest = self.recorded_crest.active()
                        || matches!(self.foam_source, FoamSource::Plunging);
                    p.spray().draw(pass, frame, crest);
                    return;
                }
                WaterDrawKey::Streaks => {
                    if p.rain
                        .as_ref()
                        .is_some_and(|rain| rain.streak_intensity() > 0.0)
                    {
                        p.draw_rain_streaks(pass, frame);
                    }
                    return;
                }
                WaterDrawKey::Overlay => {
                    if self.recorded_overlay == FieldOverlay::Queries as u32 {
                        if let Some(markers) = &p.query_markers {
                            markers.draw(
                                pass,
                                p.environment
                                    .group(frame.exposure_side)
                                    .expect("exposure side"),
                            );
                        }
                    } else {
                        p.draw_overlay(
                            pass,
                            frame,
                            self.cache_quality.knobs()[3].value == 1,
                            self.offshore_displacement,
                        );
                    }
                    return;
                }
                WaterDrawKey::Sheet | WaterDrawKey::TranslucentSheet => {
                    p.sheet.as_ref().expect("waterfall pass").draw(
                        pass,
                        frame,
                        &p.environment,
                        key == WaterDrawKey::TranslucentSheet,
                    );
                    return;
                }
                WaterDrawKey::Film => Some(p.film.as_ref().expect("film")),
                WaterDrawKey::Surface => None,
                WaterDrawKey::Mirror
                | WaterDrawKey::Visibility
                | WaterDrawKey::Gather
                | WaterDrawKey::Shafts
                | WaterDrawKey::LensCut
                | WaterDrawKey::LensResolve
                | WaterDrawKey::WetGlass
                | WaterDrawKey::OverlayDepth => return,
            };
            let under = p.underwater.as_ref().filter(|_| {
                p.gather.as_ref().is_some_and(|gather| gather.under)
                    || p.lens_history
                        .as_ref()
                        .is_some_and(underwater::history::History::compares)
            });
            let surface = under.map_or(&p.pipeline, |pipelines| &pipelines.surface);
            let river = under.map_or(p.river_pipeline.as_ref(), |pipelines| {
                pipelines.river.as_ref()
            });
            pass.set_pipeline(film.unwrap_or(surface));
            pass.set_bind_group(
                2,
                p.environment
                    .group(frame.exposure_side)
                    .expect("exposure side"),
                &[],
            );
            let field = film
                .and(p.standing_group())
                .unwrap_or_else(|| p.render_group());
            pass.set_bind_group(3, field, &[]);
            if film.is_some() {
                pass.draw(0..3, 0..1);
                return;
            }
            let wet = under.filter(|_| p.gather.as_ref().is_some_and(|g| g.under));
            if let Some(lens) = wet {
                lens.draw_medium(pass, p.lens_cut.as_ref().expect("prepared lens"));
                pass.set_pipeline(surface);
            }
            pass.set_vertex_buffer(0, p.mesh.slice(..));
            let mut river_active = false;
            if let Some(indices) = &p.indices {
                let mut drawn = 0;
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                let reduced = self.cache_quality.knobs()[3].value == 1;
                let view = prepare::support::View::new(
                    frame,
                    (self.offshore_displacement[0] + self.surf_reach).next_up(),
                );
                for draw in &p.draws {
                    if draw.is_river_body && !self.rivers_enabled {
                        continue;
                    }
                    let triangles = draw.indices(reduced);
                    if !triangles.is_empty()
                        && (self.interaction.is_some()
                            || draw.visible(frame, self.offshore_displacement))
                    {
                        if draw.river != river_active {
                            let pipeline = if draw.river {
                                river.expect("sampled river pipeline")
                            } else {
                                surface
                            };
                            pass.set_pipeline(pipeline);
                            river_active = draw.river;
                        }
                        draw.draw_supported(
                            triangles,
                            p.map.as_ref().filter(|_| self.surf_reach == 0.0),
                            &view,
                            |range| {
                                drawn += range.len();
                                // Keep the original range order at the translucent
                                // shore. A later ring must not mask an earlier
                                // contact before its colour has been blended.
                                if let Some(depth) = &p.sea_depth {
                                    pass.set_pipeline(depth);
                                    pass.draw_indexed(range.clone(), 0, 0..1);
                                    pass.set_pipeline(surface);
                                }
                                pass.draw_indexed(range, 0, 0..1);
                            },
                        );
                    }
                }
                p.recorded_indices.store(drawn, Ordering::Relaxed);
            }
            if let Some(tiles) = &p.hollow_tiles
                && tiles.index_count() > 0
            {
                if river_active {
                    pass.set_pipeline(surface);
                }
                pass.set_index_buffer(tiles.buffer.slice(..), wgpu::IndexFormat::Uint32);
                pass.draw_indexed(0..tiles.index_count(), 0, 0..1);
            }
            if let Some(lens) = wet {
                lens.draw_plumes(pass, p.interaction.as_ref());
            }
        }
    }
    fn after_opaque_runs(&self, index: usize, _: &ContributionFrame) -> bool {
        let Some(p) = &self.prepared else {
            return false;
        };
        let Some(key) = p.roster.draw(index) else {
            return false;
        };
        match key {
            WaterDrawKey::DrawGlass | WaterDrawKey::WetGlass => {
                p.glass.as_ref().expect("glass").runs()
            }
            WaterDrawKey::Overlay => self.recorded_overlay != 0,
            WaterDrawKey::OverlayDepth => {
                self.recorded_overlay != 0 && self.recorded_overlay != FieldOverlay::Queries as u32
            }
            WaterDrawKey::Visibility => p
                .mirror_visibility
                .as_ref()
                .expect("mirror visibility")
                .active(),
            WaterDrawKey::Mirror => p.mirrors.as_ref().expect("mirrors").active(),
            WaterDrawKey::Gather => p.gather.as_ref().expect("gather").runs(),
            WaterDrawKey::Shafts | WaterDrawKey::LensResolve => {
                p.gather.as_ref().is_some_and(|g| g.under)
            }
            WaterDrawKey::Streaks => p
                .rain
                .as_ref()
                .is_some_and(|rain| rain.streak_intensity() > 0.0),
            WaterDrawKey::LensCompare => p.lens_history.as_ref().expect("lens history").compares(),
            WaterDrawKey::LensCut => p.lens_cut.as_ref().expect("lens cut").runs(),
            WaterDrawKey::Sheet
            | WaterDrawKey::TranslucentSheet
            | WaterDrawKey::Film
            | WaterDrawKey::Surface
            | WaterDrawKey::Spray => true,
        }
    }

    fn encode_after_opaque(
        &mut self,
        index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        let Some(p) = &self.prepared else {
            return;
        };
        let Some(key) = p.roster.draw(index) else {
            return;
        };
        match key {
            WaterDrawKey::WetGlass => p.glass.as_ref().expect("glass").encode(pass),
            WaterDrawKey::Visibility => p
                .mirror_visibility
                .as_ref()
                .expect("mirror visibility")
                .encode(pass),
            WaterDrawKey::Mirror => p.mirrors.as_ref().expect("water mirrors").encode(pass),
            WaterDrawKey::Gather => p.gather.as_ref().expect("gather").encode(
                pass,
                p.environment
                    .group(frame.exposure_side)
                    .expect("exposure side"),
            ),
            WaterDrawKey::LensResolve => p
                .lens_cut
                .as_ref()
                .expect("lens resolver")
                .resolve(pass, frame.render_extent),
            WaterDrawKey::Shafts => {
                let quality = caustics::quality::Values::read(
                    self.light_quality.as_ref().expect("shaft quality"),
                );
                p.shafts
                    .as_ref()
                    .expect("shaft pass")
                    .encode(pass, frame, quality.shaft_divisor);
            }
            WaterDrawKey::OverlayDepth => p
                .overlay_depth
                .as_ref()
                .expect("overlay depth")
                .encode(pass, frame),
            WaterDrawKey::LensCut => p.lens_cut.as_ref().expect("lens cut").encode(pass),
            WaterDrawKey::Overlay
            | WaterDrawKey::DrawGlass
            | WaterDrawKey::Streaks
            | WaterDrawKey::LensCompare
            | WaterDrawKey::Sheet
            | WaterDrawKey::TranslucentSheet
            | WaterDrawKey::Film
            | WaterDrawKey::Surface
            | WaterDrawKey::Spray => {}
        }
    }
    fn encode_after_opaque_readback(&mut self, index: usize, encoder: &mut wgpu::CommandEncoder) {
        if let Some(p) = &mut self.prepared
            && p.roster.draw(index) == Some(WaterDrawKey::Visibility)
            && let Some(visibility) = &mut p.mirror_visibility
        {
            visibility.copy(encoder);
        }
    }
}
impl thrum_render::contribution::FeaturePicking for Water {}
impl thrum_render::contribution::FeatureShadows for Water {}
#[cfg(not(target_arch = "wasm32"))]
impl Water {
    fn publish_resize(&mut self, replacement: prepare::resize::Replacement) {
        replacement.install(self.prepared.as_mut().expect("prepared water"));
        let bytes = self.resource_bytes();
        self.report.lock().expect("water report").resources = bytes;
    }
}

impl thrum_render::contribution::FeatureCameras for Water {
    fn secondary_view_slots(&self) -> Vec<thrum_render::contribution::SecondaryViewSlot> {
        if self.profile.scene_mirror {
            optics::mirror::slots()
        } else {
            Vec::new()
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn secondary_resize_job(
        &self,
    ) -> Result<
        Option<thrum_render::contribution::SecondaryResizeJob>,
        thrum_render::runtime::FrameError,
    > {
        Ok(self
            .prepared
            .as_ref()
            .and_then(|state| prepare::resize::mirrors(state, Self::publish_resize)))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn extent_resize_job(
        &self,
        extent: [u32; 2],
        resize_secondary: bool,
    ) -> Result<
        Option<thrum_render::contribution::ExtentResizeJob>,
        thrum_render::runtime::FrameError,
    > {
        Ok(self.prepared.as_ref().and_then(|state| {
            prepare::resize::job(state, Some(extent), resize_secondary, Self::publish_resize)
        }))
    }
    fn needs_render_capacity(&self, extent: [u32; 2]) -> bool {
        self.prepared.as_ref().is_some_and(|p| {
            p.overlay_depth
                .as_ref()
                .is_some_and(|depth| depth.needs_capacity(extent))
                || p.lens_history
                    .as_ref()
                    .is_some_and(|lens| lens.needs_capacity(extent))
        })
    }
}
impl thrum_render::contribution::FeatureEffects for Water {
    fn effect_graph(&self) -> EffectGraph {
        self.prepared
            .as_ref()
            .map_or_else(EffectGraph::default, prepare::WaterWorldState::graph)
    }
    fn effect_draw_target(
        &self,
        index: usize,
    ) -> Option<&thrum_render::contribution::EffectDrawTarget> {
        self.prepared.as_ref()?.target(index)
    }
    fn draw_effect(
        &mut self,
        index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        if let Some(p) = &self.prepared
            && let Some(local) = p.roster.caustic(index)
            && let Some(caustics) = &p.caustics
        {
            caustics.draw(local, pass, frame, p.render_group());
        }
    }
    fn effect_runs(&self, index: usize, frame: &ContributionFrame) -> bool {
        let Some(p) = &self.prepared else {
            return false;
        };
        let Some(key) = p.roster.effect(index) else {
            return false;
        };
        match key {
            WaterPassKey::Ambient(local) => {
                p.ambient.as_ref().expect("ambient").pass_has_work(local)
            }
            WaterPassKey::Flow(_) => self.flow.as_ref().is_some_and(flow::Flow::runs),
            WaterPassKey::Interaction => p.interaction.as_ref().expect("interaction").pending(),
            WaterPassKey::SurfCache => true,
            WaterPassKey::Foam => p.foam.as_ref().expect("foam").pending(),
            WaterPassKey::Rain(_) => p.rain.as_ref().expect("rain").pending,
            WaterPassKey::Caustics(local) => {
                !frame.time.capture && p.caustics.as_ref().expect("caustics").runs(local)
            }
        }
    }

    fn encode_effect(
        &mut self,
        index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        let Some(p) = &self.prepared else {
            return;
        };
        let Some(key) = p.roster.effect(index) else {
            return;
        };
        match key {
            WaterPassKey::Ambient(local) | WaterPassKey::Flow(local) => p
                .ambient
                .as_ref()
                .expect("ambient")
                .encode_pass(local, pass),
            WaterPassKey::Interaction => p.interaction.as_ref().expect("interaction").encode(pass),
            WaterPassKey::SurfCache => p.surf_cache.as_ref().expect("surf cache").encode(pass),
            WaterPassKey::Foam => p.foam.as_ref().expect("foam").encode(pass),
            WaterPassKey::Rain(local) => p.rain.as_ref().expect("rain").bands.encode(local, pass),
            WaterPassKey::Caustics(local) => p
                .caustics
                .as_ref()
                .expect("caustics")
                .encode(local, pass, frame),
        }
    }
    fn tick_has_work(&self, _index: usize) -> bool {
        self.prepared
            .as_ref()
            .and_then(|p| p.query.as_ref())
            .is_some_and(query::gpu::Readback::has_work)
    }
    fn encode_tick_upload(
        &mut self,
        _index: usize,
        encoder: &mut wgpu::CommandEncoder,
        _step: std::time::Duration,
    ) {
        self.flow_query_pending = None;
        let resources_grew = if let Some(p) = &mut self.prepared
            && let Some(query) = &mut p.query
        {
            let live = query.live_forcing();
            let live = live
                .as_ref()
                .map(|field| field.lock().expect("live query field"));
            let map = self.map.lock().expect("water map lock");
            let grew = query.record(
                &p.queue,
                &self.spectrum,
                &self.profile,
                self.force_heights,
                &map,
                p.map.as_ref(),
                p.interaction.as_ref(),
                live.as_ref().and_then(|field| field.as_ref()),
            );
            if let Some(time) = query.flow_query_time()
                && self
                    .flow
                    .as_ref()
                    .is_some_and(|flow| flow.needs_query(time))
                && let Some(ambient) = &mut p.ambient
                && ambient.flow_pass_start().is_some()
            {
                // Tick submissions may come between any two displayed frames.
                // Reconstruct the one field at the source frame's time before
                // reading it, including points posted since that view was made.
                ambient.upload_flow(&p.queue, time);
                for index in p.roster.flow() {
                    let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                        label: Some("river flow bands for query"),
                        timestamp_writes: None,
                    });
                    ambient.encode_pass(index, &mut pass);
                }
                self.flow_query_pending = Some(time);
            }
            grew
        } else {
            false
        };
        if resources_grew {
            self.report.lock().expect("water report").resources = self.resource_bytes();
        }
    }
    fn encode_tick(&mut self, _index: usize, pass: &mut wgpu::ComputePass<'_>) {
        if let Some(query) = self.prepared.as_ref().and_then(|p| p.query.as_ref()) {
            query.encode(pass);
        }
    }
    fn encode_tick_readback(&mut self, _index: usize, encoder: &mut wgpu::CommandEncoder) {
        if let Some(query) = self.prepared.as_ref().and_then(|p| p.query.as_ref()) {
            query.copy(encoder);
        }
    }
    fn tick_submitted(&mut self, _passes: &[usize]) {
        if let Some(time) = self.flow_query_pending.take()
            && let Some(flow) = &mut self.flow
        {
            flow.submit_query(time);
            self.report
                .lock()
                .expect("water report")
                .flow_query_evaluations += 1;
        }
        if let Some(query) = self.prepared.as_mut().and_then(|p| p.query.as_mut()) {
            query.submit();
        }
    }
}
impl thrum_render::contribution::FeatureQuality for Water {
    fn owns_sun_path(&self) -> bool {
        self.sun_path_provider().is_some()
    }

    fn stage_reprepare(&mut self, sun_path: Option<&mut thrum_render::sun_path::SunPathProvider>) {
        let selection = self
            .quality_request
            .0
            .lock()
            .expect("water quality request")
            .selection
            .take();
        if let Some(selection) = selection {
            self.quality.asked = selection;
            self.apply_quality();
            if let (Some(target), Some(next)) = (sun_path, self.sun_path_provider()) {
                *target = next;
            }
            self.carried = self.prepared.take().map(|p| Box::new(p.into_carried()));
        } else if self.prepared.is_none()
            && let (Some(target), Some(next)) = (sun_path, self.sun_path_provider())
        {
            // Water that comes into a running scene has to bring its own field.
            *target = next;
        }
    }

    fn wants_reprepare(&self) -> bool {
        self.quality_request.pending().is_some()
    }
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.rain_quality
            .iter()
            .chain(self.light_quality.iter())
            .chain(self.optics_quality.iter())
            .chain(self.mirror_quality.iter())
            .chain(self.foam_quality.iter())
            .chain(std::iter::once(&self.cache_quality))
            .chain(self.flow.iter().map(|flow| &flow.quality))
            .chain(self.falls.iter().map(|falls| &falls.quality))
            .flat_map(|settings| settings.knobs().iter().cloned())
            .collect()
    }
    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        if name == falls::SPACING
            && let Some(falls) = &mut self.falls
        {
            return falls.quality.set(name, value);
        }
        if matches!(name, flow::CADENCE | flow::DEPTH)
            && let Some(flow) = &mut self.flow
        {
            return flow.quality.set(name, value);
        }
        if let Some(settings) = self.light_quality.as_mut()
            && settings.knobs().iter().any(|knob| knob.name == name)
        {
            return settings.set(name, value);
        }
        if let Some(settings) = self
            .optics_quality
            .iter_mut()
            .chain(self.mirror_quality.iter_mut())
            .chain(self.foam_quality.iter_mut())
            .chain(std::iter::once(&mut self.cache_quality))
            .find(|settings| settings.knobs().iter().any(|knob| knob.name == name))
        {
            return settings.set(name, value);
        }
        self.rain_quality
            .as_mut()
            .ok_or_else(|| QualityError::UnknownKnob { name: name.into() })?
            .set(name, value)
    }
    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        if let Some(flow) = self.flow.as_mut()
            && let Some(depth) = self.quality_request.take_depth()
        {
            flow.quality
                .set(flow::DEPTH, u32::from(depth == quality::RiverDepth::Full))
                .expect("declared river depth knob");
        }
        let invalidation = self
            .rain_quality
            .as_mut()
            .map_or(QualityInvalidation::None, QualitySettings::commit);
        if invalidation == QualityInvalidation::EffectHistory
            && let Some(rain) = self
                .prepared
                .as_mut()
                .and_then(|prepared| prepared.rain.as_mut())
        {
            rain.invalidate();
        }
        let light = self
            .light_quality
            .as_mut()
            .map_or(QualityInvalidation::None, QualitySettings::commit);
        let optics = self
            .optics_quality
            .as_mut()
            .map_or(QualityInvalidation::None, QualitySettings::commit);
        let mirror = self
            .mirror_quality
            .as_mut()
            .map_or(QualityInvalidation::None, QualitySettings::commit);
        let foam = self
            .foam_quality
            .as_mut()
            .map_or(QualityInvalidation::None, QualitySettings::commit);
        let cache = self.cache_quality.commit();
        if cache == QualityInvalidation::EffectHistory {
            self.cache_cadence = wave_quality::Cadence::default();
            self.cascade_cadence = wave_quality::Cadence::default();
        }
        let falls = self
            .falls
            .as_mut()
            .map_or(QualityInvalidation::None, |falls| falls.quality.commit());
        invalidation
            .max(light)
            .max(optics)
            .max(mirror)
            .max(foam)
            .max(cache)
            .max(falls)
            .max(
                self.flow
                    .as_mut()
                    .map_or(QualityInvalidation::None, |flow| flow.quality.commit()),
            )
    }
}
impl FeatureEntry for Water {
    fn memory(&self) -> Vec<thrum_render::memory::MemoryHeld> {
        vec![thrum_render::memory::MemoryHeld {
            owner: "water".into(),
            parts: self.resource_bytes(),
            missing: None,
        }]
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<thrum_render::contribution::ContributionCandidate, thrum_render::runtime::FrameError>
    {
        let support = quality::Support::from_limits(&surface.limits);
        let profile = self.effective_profile_for(support);
        let (prepared, previous_report) = self.prepare_state(surface, profile, None)?;
        let graph = prepared.graph();
        let draw_targets = prepared.draw_targets();
        Ok(thrum_render::contribution::ContributionCandidate::new(
            self.passes(),
            graph,
            move |water: &mut Self| {
                if water.quality_support != support {
                    water.quality_support = support;
                    water.apply_quality();
                }
                water.carried = None;
                water.install_prepared(prepared, true, previous_report);
            },
        )
        .with_effect_draw_targets(draw_targets))
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    fn rebuild(
        &mut self,
        surface: &SceneSurface<'_>,
    ) -> Result<(), thrum_render::runtime::FrameError> {
        let support = quality::Support::from_limits(&surface.limits);
        if self.quality_support != support {
            self.quality_support = support;
            self.apply_quality();
        }
        let carried = self.carried.take().map(|state| *state);
        let reset_query = !carried.as_ref().is_some_and(prepare::Carried::has_query);
        let (prepared, previous_report) = self.prepare_state(surface, self.profile, carried)?;
        self.install_prepared(prepared, reset_query, previous_report);
        Ok(())
    }
    #[expect(
        clippy::too_many_lines,
        reason = "one frame transaction preserves the committed and displayed map reads and records water producers in order"
    )]
    fn encode_upload(&mut self, encoder: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let Some(p) = self.prepared.as_mut() else {
            return;
        };
        self.camera = (frame.view_id.audience(), frame.camera);
        *p.recorded_indices.get_mut() = 0;
        if let Some(work) = &p.river_work {
            encoder.clear_buffer(work, 0, None);
        }
        let now = display_seconds(frame.time);
        let live = self
            .live_waves
            .as_mut()
            .and_then(|field| field.sample(frame.time, now));
        self.recorded_forcing = live.as_ref().map(|frame| frame.witness.clone());
        let anchor = [frame.camera[0].floor(), frame.camera[2].floor()];
        self.recorded_crest = live.as_ref().map_or_else(
            || {
                self.crest_wind
                    .map_or_else(bytemuck::Zeroable::zeroed, |wind| {
                        crest::Crests::new(
                            &self.spectrum.long,
                            wind,
                            anchor,
                            now,
                            self.height_rms,
                            self.profile.waves.choppiness,
                        )
                    })
            },
            |sample| sample.crests(anchor, now),
        );
        if self.recorded_crest.active() {
            if let Some(mailbox) = &self.interaction {
                mailbox.clear_crests(frame.time.tick, &mut self.recorded_crest);
            } else if let Some(mailbox) = &self.query {
                mailbox.clear_crests(frame.time, &mut self.recorded_crest);
            }
        }
        self.offshore_displacement = self.recorded_crest.expand_bounds(
            live.as_ref()
                .map_or(self.offshore_base, |sample| sample.displacement),
        );
        self.recorded_overlay = self.overlay.as_ref().map_or(0, OverlaySelection::word);

        // The procedural Gale can move beyond its previous reconstruction
        // footprint during a hitch. Give the first view back current water
        // only, then resume motion from that submitted view.
        let gale_hitch = self.recorded_crest.active()
            && p.roster.position(WaterDrawKey::Spray).is_some()
            && self
                .history
                .previous
                .is_some_and(|p| frame.time.tick.saturating_sub(p.endpoint.tick) > 8);
        // A camera cut resets motion vectors. Water already in flight
        // belongs to the world clock and continues across that cut.
        let restart = self.world_previous.is_none_or(|p| {
            frame.time.epoch != p.endpoint.epoch
                || frame.time.timeline != p.endpoint.timeline
                || frame.time.tick_duration != p.endpoint.tick_duration
                || frame.time.tick < p.endpoint.tick
        });
        self.invalid = self.history.previous.is_none()
            || frame.history_reset
            || gale_hitch
            || restart
            || now < self.history.previous.map_or(now, |p| p.seconds);
        let cache_levels = self.cache_quality.knobs()[0].value;
        let cache_changed = self.submitted_cache_levels != cache_levels;
        let mesh_density = self.cache_quality.knobs()[3].value;
        // A different triangulation can invalidate water reprojection even
        // while the camera and opaque scene still have a valid predecessor.
        self.invalid |= cache_changed || self.submitted_mesh_density != mesh_density;
        let raised = {
            let map = self.map.lock().expect("water map lock");
            // Surf and live waves shape the fields beyond what a body's gains say.
            let plain = self.mapped && live.is_none() && map.surf_profile().is_none();
            self.raised.record(plain.then_some(&map))
        };
        let refresh = frame.history_reset || frame.time.capture || gale_hitch || raised;
        let anchor = [f64::from(frame.camera[0]), f64::from(frame.camera[2])];
        let (rebuild_cache, cache_age) = self.cache_cadence.record(
            self.cache_quality.knobs()[1].value,
            now,
            refresh || cache_changed,
        );
        let (rebuild_visual, cascade_age) =
            self.cascade_cadence
                .record(self.cache_quality.knobs()[2].value, now, refresh);
        if let Some(ambient) = &mut p.ambient {
            ambient.set_active_cache_levels(cache_levels);
            ambient.set_display_work(
                self.raised
                    .wind(self.display_only.map(|visual| rebuild_visual || !visual)),
                rebuild_cache && self.raised.swell(),
            );
        }
        let previous = self.world_previous.map_or(now, |p| p.seconds);
        let map = self.map.lock().expect("water map lock");
        let rivers_enabled = map.rivers_enabled();
        let flow_bands_enabled = rivers_enabled && map.flow_bands_enabled();
        self.rivers_enabled = rivers_enabled;
        let live_map = live.as_ref().and_then(|sample| sample.map.as_deref());
        let surface_map = live_map.unwrap_or(&map);
        let row = reference_row(surface_map, self.body);
        let film = p.film_reader();
        let displayed = match &mut p.map {
            Some(gpu) => {
                let displayed = gpu.record(&p.queue, surface_map, frame.time, live_map.is_some());
                if let Some(tiles) = &mut p.hollow_tiles {
                    tiles.record(&p.queue, displayed.hollows);
                    self.report
                        .lock()
                        .expect("water report")
                        .hollow_surface_vertices = tiles.index_count() / 6 * 4;
                }
                displayed
            }
            None => map_gpu::Displayed::open(surface_map),
        };
        let displayed_map = displayed.map;
        if let Some((mirrors, quality)) = p.mirrors.as_mut().zip(self.mirror_quality.as_ref()) {
            mirrors.record(
                &p.queue,
                frame,
                displayed_map,
                (
                    (!self.mapped).then_some(self.body),
                    p.wet_ground.as_ref().filter(|_| film.is_some()),
                    displayed.hollows,
                ),
                &self.opaque,
                (
                    quality,
                    p.mirror_visibility
                        .as_mut()
                        .expect("prepared mirror visibility"),
                ),
            );
        }
        if self.recorded_overlay == FieldOverlay::Queries as u32
            && let Some((markers, mailbox)) = p.query_markers.as_mut().zip(self.query.as_ref())
        {
            markers.record(&p.queue, &mailbox.markers(displayed_map));
        }
        let light_quality = self
            .light_quality
            .as_ref()
            .map(caustics::quality::Values::read);
        if let Some((caustics, quality)) = p.caustics.as_mut().zip(light_quality) {
            let direct_sun_visible = self.caustics_direct_sun.load(Ordering::Relaxed);
            if direct_sun_visible {
                self.sheets.record(displayed_map, frame.view_proj);
            }
            caustics.record(
                &p.queue,
                frame,
                self.mapped
                    .then_some((displayed_map, displayed.columns_changed, &self.sheets)),
                row.level,
                live.as_ref()
                    .map_or(self.spectrum.tail_slope_variance, |sample| {
                        f64::from(sample.tail)
                    }),
                quality,
                (direct_sun_visible, self.caustic_tap.is_some()),
            );
        }
        if let Some(rain) = &mut p.rain {
            rain.record(
                &p.queue,
                &map,
                frame,
                (now, previous),
                self.rain_quality.as_ref().expect("prepared rain settings"),
                self.invalid || frame.time.capture,
            );
        }
        let solar_radius = frame
            .environment
            .map_or(0.0, |e| e.true_sun.angular_radius_radians);
        // The displayed sheet has already swept the scene's triangles.
        // Consume its paths for this tick only when the map inputs agree.
        let carriage = records::carriage(now, self.profile.carriage_period);
        let mut paths = None;
        if let (Some(config), Some(sheet)) = (&self.falls, &mut p.sheet) {
            paths = sheet.record(
                &p.queue,
                config,
                displayed_map,
                (now, previous, carriage),
                (
                    live.as_ref().map_or_else(
                        || {
                            self.foam
                                .as_ref()
                                .map(|foam| foam.input.wind())
                                .or(self.crest_wind)
                                .unwrap_or_default()
                        },
                        |forcing| forcing.wind,
                    ),
                    solar_radius,
                ),
                (restart, self.invalid || frame.time.capture),
            );
        }
        if !frame.time.capture
            && let (Some(config), Some(plunges)) = (&self.falls, &mut p.plunges)
            && plunges.record(
                config,
                &map,
                frame.time,
                restart,
                p.interaction.is_some(),
                paths.filter(|_| config.same_paths(displayed_map, &map)),
            )
            && let Some(foam) = &p.foam
        {
            foam.write_plunges(&p.queue, frame.time, plunges);
        }
        if let Some(interaction) = &mut p.interaction {
            interaction.record(&p.queue, encoder, frame, &map, p.plunges.as_ref());
        }
        let flow_age = self.flow.as_mut().map_or(0.0, |flow| {
            flow.record(frame, now, self.invalid, flow_bands_enabled)
        });
        if let Some(gather) = &mut p.gather {
            gather.mirror_stand_in = self.requested.scene_mirror && !self.profile.scene_mirror;
            if let Some(mesh) = &mut p.rest_mesh {
                mesh.set_surf_density(mesh_density == 1);
            }
            let underwater_admitted = self
                .underwater
                .as_mut()
                .zip(p.rest_mesh.as_ref())
                .is_some_and(|(water, mesh)| {
                    let expanded_crest = live.is_some() || self.recorded_crest.active();
                    let horizontal = if expanded_crest {
                        f64::from(self.offshore_displacement[0])
                    } else if displayed_map.surf_profile().is_some() {
                        self.lens_horizontal
                    } else {
                        water.ambient_reach(now)
                    };
                    let admission = underwater::Admission {
                        mesh,
                        contact: underwater::contact_reach(displayed_map, p.glass.is_some()),
                        horizontal,
                        transformed_ceiling: self
                            .surf_cache_bounds
                            .map(|limits| f64::from(limits[1])),
                        live_ceiling: expanded_crest
                            .then(|| f64::from(self.offshore_displacement[1])),
                        wake: p.interaction.as_ref(),
                        wind_current: cache_age == 0.0
                            && (cascade_age == 0.0 || !self.display_only.contains(&true)),
                        rain: p.rain.as_ref().map_or(0.0, rain::Rain::height_bound),
                        flow: self
                            .flow
                            .as_ref()
                            .filter(|_| flow_bands_enabled)
                            .map_or([0.; 2], |flow| flow.height_bound(flow_age)),
                        domain: if self.mapped {
                            underwater::ShortWaveDomain::Mapped
                        } else {
                            underwater::ShortWaveDomain::Open(row.gains)
                        },
                        level: row.level,
                    };
                    let admitted = water.admitted(frame, displayed_map, now, &admission);
                    let ceiling = if admitted {
                        water.column_ceiling(frame, displayed_map, &admission, displayed.candidates)
                    } else {
                        f64::INFINITY
                    };
                    p.lens_cut.as_mut().expect("underwater cut").record(
                        &p.queue,
                        frame,
                        &admission,
                        admitted,
                        ceiling,
                        p.hollow_tiles.as_ref(),
                    );
                    admitted
                });
            let shaft_extent =
                light_quality
                    .filter(|_| p.shafts.is_some())
                    .map_or([0; 2], |quality| {
                        caustics::shafts::Shafts::extent(frame.render_extent, quality.shaft_divisor)
                    });
            gather.record(
                &p.queue,
                frame,
                self.mapped.then_some(displayed_map),
                (
                    &self.opaque,
                    p.sheet
                        .as_ref()
                        .map_or(&[], falls::sheet::Sheet::reflectors),
                ),
                row.level,
                self.offshore_displacement,
                live.as_ref()
                    .map_or(self.mirror_roughness, |sample| sample.mirror_roughness)
                    .with_foam(p.foam.is_some()),
                underwater_admitted,
                film,
                shaft_extent,
                self.optics_quality.as_ref(),
            );
        }
        let inlet = surf::inlet(displayed_map, &self.spectrum.long, now);
        if let Some(cache) = &mut p.surf_cache {
            cache.record(
                &p.queue,
                (&self.spectrum, inlet),
                self.layer_heights,
                frame,
                (
                    self.surf_cache_bounds,
                    (self.offshore_displacement[0] + self.surf_reach).next_up(),
                    self.recorded_overlay == FieldOverlay::Breaking as u32,
                    mesh_density == 1,
                ),
                [now, now - previous, self.profile.waves.choppiness],
            );
        }
        if let Some(spray) = &mut p.impact_spray {
            let hits = p
                .interaction
                .as_ref()
                .expect("impact spray requires interaction")
                .impacts();
            spray.record(&p.queue, frame.time, frame.generation, &map, hits);
        }
        if let Some(foam) = &mut p.foam {
            if let Some(live) = &live {
                foam.update_forcing(
                    live.wind,
                    live.jacobian_variances,
                    column::long_bounds(&live.long),
                );
            } else {
                foam.sample_scenic_wind();
            }
            let long = live
                .as_ref()
                .map_or(self.spectrum.long.as_slice(), |sample| &sample.long);
            let choppiness = live
                .as_ref()
                .map_or(self.profile.waves.choppiness, |sample| sample.choppiness);
            self.invalid |= foam.record(
                &p.queue,
                displayed_map,
                encoder,
                frame,
                long,
                choppiness,
                now,
                p.interaction
                    .as_ref()
                    .map_or(&[], interaction::gpu::Interaction::impacts),
                foam::Budget::read(self.foam_quality.as_ref().expect("foam quality settings")),
            );
        }
        if let Some(pattern) = &self.foam_pattern {
            self.invalid |= p.record_pattern(pattern, frame.generation);
        }
        if let Some(query) = &mut p.query {
            query.record_frame(frame.time, &map);
        }
        drop(map);
        let sample = records::Presentation::sample(
            now,
            frame.time,
            row.level,
            self.history.previous.filter(|_| !self.invalid),
        );
        self.recorded = Some(sample);
        let previous_level = self.history.previous.map_or(row.level, |p| p.level);
        if let Some(ambient) = &mut p.ambient {
            if let Some(live) = &live {
                ambient
                    .set_live_choppiness(live.choppiness)
                    .expect("bounded choppiness");
                ambient
                    .upload_forcing(&p.queue, encoder, &live.publication, now, anchor, &[])
                    .expect("validated live forcing and camera");
            } else {
                ambient
                    .upload(&p.queue, encoder, &self.spectrum, now, anchor, &[])
                    .expect("validated water spectrum and camera");
            }
        }
        let mut parameters = records::Parameters::new(
            row,
            &self.spectrum,
            p.ambient.as_ref(),
            now - previous,
            self.invalid,
            previous_level,
            self.long_variances,
            self.height_rms,
            self.layer_heights,
            self.profile.deep_scatter,
            carriage,
        );
        parameters.overlay[0] = self.recorded_overlay;
        // The last lane travels with every surface view, including configurations
        // without the overlay. Keep slope statistics identical at every quality.
        parameters.overlay[3] = 2 + u32::from(
            self.quality
                .runs
                .level(quality::Setting::SurfaceDetail)
                .min(2),
        );
        if matches!(self.recorded_overlay, value if value == FieldOverlay::ShoreLag as u32
            || value == FieldOverlay::ShoreExposure as u32)
            && let Some(incident) = overlay::shore_component(&self.spectrum.long)
        {
            parameters.overlay[1..3].copy_from_slice(&incident);
        }
        parameters.crest_now = self.recorded_crest;
        parameters
            .crest_now
            .set_spray_exposure(sample.exposure, frame.render_extent[1]);
        parameters.crest_before = if self.invalid {
            self.recorded_crest
        } else {
            self.history.previous_crest.unwrap_or(self.recorded_crest)
        };
        if let Some(live) = &live {
            parameters.lengths[3] = live.tail;
            parameters.scatter[3] = live.rms;
            parameters.heights = live.heights;
            parameters.long_covariance = live.covariance;
        }
        // An overturning sheet resolves material detail even at Low.
        if parameters.lengths[3] > 0. && (parameters.overlay[3] > 2 || p.surf_cache.is_some()) {
            parameters.ripples =
                records::ripples::frame(self.spectrum.cascades[2].length(), now, sample.exposure);
        }
        parameters.recovery = live
            .as_ref()
            .map_or(self.recovery, |sample| sample.recovery);
        if let Some(cache) = &p.surf_cache {
            // The cache and all surface passes use the same rest grid.
            parameters.long_covariance[6][3] = cache.plunge_centre[0];
            parameters.long_covariance[7][3] = cache.plunge_centre[1];
            parameters.cavity = cache.cavity(now);
            parameters.inlet = inlet;
        }
        // The extra lane holds the geometric disc radius. The shader
        // folds it into the covariance of the sun-reflecting normals.
        parameters.long_covariance[5][3] = solar_radius;
        parameters.set_cache_budget(
            cache_levels,
            live.as_ref()
                .map_or(self.full_long_covariance, |sample| sample.full_covariance),
        );
        parameters.set_wave_age(
            cache_age,
            self.display_only
                .map(|visual| if visual { cascade_age } else { 0.0 }),
        );
        // The solved cross-shore direction uses w on unused covariance rows.
        if let Some(surf) = &p.surf {
            parameters.long_covariance[2][3] = surf.section_axis[0];
            parameters.long_covariance[3][3] = surf.section_axis[1];
            parameters.long_covariance[4][3] = f32::from(mesh_density == 1);
        }
        if let Some(flow) = &mut self.flow {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "display age is in GPU seconds"
            )]
            {
                parameters.cache[0][3] = flow_age as f32;
                // The long-wave covariance occupies xyz. w on row 0 is
                // the swell age, w on row 1 is the river refinement mode.
                parameters.long_covariance[1][3] =
                    if flow.inspection == Some(RiverInspection::Raster) {
                        -1.
                    } else {
                        f32::from(flow.depth() == quality::RiverDepth::Play)
                    };
            }
            if flow.runs()
                && let Some(ambient) = &mut p.ambient
            {
                ambient.upload_flow(&p.queue, now);
            }
        }
        if let Some(history) = &mut p.lens_history {
            let admitted = p.gather.as_ref().is_some_and(|gather| gather.under);
            history.record(&p.queue, frame, admitted, self.invalid, &self.opaque);
            if let Some(glass) = &mut p.glass {
                glass.record(&p.queue, frame, admitted, history);
            }
        }
        if let Some((history, ambient)) = p.wave_history.as_mut().zip(p.ambient.as_ref()) {
            history.record(encoder, &p.queue, ambient, &parameters, frame.camera);
        }
        p.queue
            .write_buffer(&p.parameters, 0, bytemuck::bytes_of(&parameters));
    }

    fn submitted(&mut self, history_advanced: bool) {
        if history_advanced {
            self.history.previous_crest = Some(self.recorded_crest);
        }
        if let Some(p) = &mut self.prepared {
            if let Some(mirrors) = &mut p.mirrors {
                mirrors.submitted(history_advanced);
                let mut report = self.report.lock().expect("water report");
                report.submitted_mirrors = Some(mirrors.draws);
                report.submitted_mirror_visibility = mirrors.used_visibility;
            }
            if let Some(visibility) = &mut p.mirror_visibility {
                visibility.submitted(history_advanced);
            }
            if let Some(ambient) = &mut p.ambient {
                ambient.display_submitted();
            }
            if let Some(history) = &mut p.wave_history {
                history.submitted(history_advanced);
            }
            if let Some(history) = &mut p.lens_history {
                history.submitted(history_advanced);
            }
            if let Some(sheet) = &mut p.sheet {
                sheet.submitted(history_advanced);
            }
            if let Some(plunges) = &mut p.plunges {
                plunges.submitted(history_advanced);
            }
            if let Some(glass) = &mut p.glass {
                glass.submitted(history_advanced);
            }
        }
        if self.live_waves.is_some() {
            let mut report = self.report.lock().expect("water report");
            report.submitted_forcing = self.recorded_forcing.as_ref().map(|witness| {
                (
                    witness.publication.revision(),
                    witness.publication.target_band_variances(),
                )
            });
            report.submitted_forcing_witness = self.recorded_forcing.take();
        }
        if let Some(sample) = self.recorded {
            self.cache_cadence.submit(sample.seconds, history_advanced);
            self.cascade_cadence
                .submit(sample.seconds, history_advanced);
        }
        if history_advanced
            && let Some(caustics) = self
                .prepared
                .as_mut()
                .and_then(|prepared| prepared.caustics.as_mut())
        {
            caustics.submitted();
        }
        if let Some(sample) = self.recorded {
            let now = sample.seconds;
            let mut report = self.report.lock().expect("water report");
            report.prior_water_seconds = report.water_seconds;
            report.water_seconds = Some(now);
            if let Some(flow) = &mut self.flow {
                flow.submit(history_advanced);
                report.flow_bands_ran = Some(flow.runs());
                report.river_depth =
                    (flow.inspection != Some(RiverInspection::Raster)).then(|| flow.depth());
                report.submitted_flow_age = Some(flow.field_age(now));
            }
        }
        if self.underwater.is_some() {
            self.report
                .lock()
                .expect("water report")
                .underwater_admitted = self
                .prepared
                .as_ref()
                .and_then(|p| p.gather.as_ref())
                .map(|gather| gather.under);
        }
        if let Some(rain) = self
            .prepared
            .as_mut()
            .and_then(|prepared| prepared.rain.as_mut())
        {
            rain.submitted();
            let mut report = self.report.lock().expect("water report");
            report.rain_drops = Some(rain.recorded_drops);
            report.rain_impacts = rain.impacts();
        }
        if history_advanced {
            if let Some(p) = &mut self.prepared {
                self.submitted_cache_levels = self.cache_quality.knobs()[0].value;
                self.submitted_mesh_density = self.cache_quality.knobs()[3].value;
                if let Some(spray) = &mut p.impact_spray {
                    spray.submit();
                }
                let (pattern, changed) = p.submit_pattern();
                let mut report = self.report.lock().expect("water report");
                report.lens_history_valid = p
                    .lens_history
                    .as_ref()
                    .map(underwater::history::History::history_valid);
                let (audience, eye) = self.camera;
                let player = audience.trailing_zeros() as usize;
                if player < report.players.len() {
                    report.players[player] = Some(WaterCameraReport {
                        eye,
                        previous_eye: self.history.eye,
                        mirrors: p.mirrors.as_ref().map_or([None; 2], |m| m.draws),
                        lens_history_valid: report.lens_history_valid,
                    });
                }
                self.history.eye = Some(eye);
                report.submitted_wind_bands = p.ambient.as_ref().map(|_| {
                    self.raised.wind(
                        self.display_only
                            .map(|visual| !visual || self.cascade_cadence.evaluates()),
                    )
                });
                report.submitted_long_cache = p
                    .ambient
                    .as_ref()
                    .map(|_| self.cache_cadence.evaluates() && self.raised.swell());
                report.submitted_surface_history_valid = Some(!self.invalid);
                let drawn = p.recorded_indices.load(Ordering::Relaxed);
                report.drawn_surface_indices = Some(drawn);
                report.drawn_depth_indices = Some(if p.sea_depth.is_some() { drawn } else { 0 });
                report.submitted_surface_indices =
                    Some(p.surface_indices[usize::from(self.cache_quality.knobs()[3].value == 1)]);
                if let Some(tap) = &self.river_tap {
                    tap.0.lock().expect("river work").clone_from(&p.river_work);
                }
                report.foam_pattern = pattern;
                report.foam_pattern_invalidations += u64::from(changed);
                if let Some(tap) = &self.surf_tap {
                    *tap.0.lock().expect("surf witness") =
                        p.surf_cache.as_ref().map(|cache| cache.witness(&p.mesh));
                }
            }
            self.world_previous = self.recorded;
            self.history.previous = self.recorded.take();
            if let Some(map) = self.prepared.as_mut().and_then(|p| p.map.as_mut()) {
                map.commit();
            }
            if let Some(query) = self.prepared.as_mut().and_then(|p| p.query.as_mut()) {
                query.submit_frame();
            }
            if let Some(interaction) = self.prepared.as_mut().and_then(|p| p.interaction.as_mut()) {
                self.report.lock().expect("water report").interaction = interaction.submit();
                if let Some(tap) = &self.interaction_tap {
                    *tap.0.lock().expect("interaction witness") = interaction.witness();
                }
            }
            if let Some(foam) = self.prepared.as_mut().and_then(|p| p.foam.as_mut()) {
                self.report.lock().expect("water report").foam = foam.submit();
                if let Some(tap) = &self.foam_tap {
                    *tap.0.lock().expect("foam witness") = foam.witness();
                }
            }
        }
    }
}
