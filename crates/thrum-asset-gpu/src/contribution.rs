//! `thrum_render::contribution` trait implementations for [`CookedAssets`].

#[cfg(not(target_arch = "wasm32"))]
use thrum_render::contribution::FeatureEffects as _;

use super::{
    Arc, COPIES, CasterChanges, ContributionFrame, ContributionPasses, CookedAssets, CookedView,
    Duration, FeatureEntry, Instant, Live, ModelInstances, Pending, PickPass, QualityError,
    QualityInvalidation, QualityKnob, SceneSurface, SecondaryShadowCascade, ShadowBounds, Solid,
    SwapRecord, Tentative, Thing, draw, font_candidate, font_stamp, instances, load, offer_leases,
    publish_ground, share_device, skin,
};

impl thrum_render::contribution::RenderFeature for CookedAssets {
    type ViewState = CookedView;

    fn settled(&self, _: u32) -> bool {
        self.live.as_ref().is_none_or(|live| {
            live.pending.is_none()
                && live.tentative.is_none()
                && live.mailbox.settled()
                && live
                    .remote
                    .as_ref()
                    .is_none_or(load::remote::Remote::settled)
                && self.material.settled()
        })
    }

    fn capabilities(&self) -> thrum_render::contribution::FeatureCapabilities {
        use thrum_render::contribution::{
            FeatureCapabilities, LampShadow, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: self.slot,
            shadows: ShadowCapability::Cast {
                sun: true,
                lamp: LampShadow::Draw,
            },
            views: ViewSupport::Secondary,
            ray_instances: true,
        }
    }

    fn exchange_view(&mut self, view: &mut Self::ViewState) {
        use std::mem::swap;
        let Some(live) = &mut self.live else {
            return;
        };
        swap(&mut live.secondary_views, &mut view.secondary);
        let Some((set, bound)) = &mut live.current else {
            view.product = std::sync::Weak::new();
            view.bound = None;
            return;
        };
        if !std::ptr::eq(view.product.as_ptr(), Arc::as_ptr(set)) {
            view.product = Arc::downgrade(set);
            view.bound = live
                .pipelines
                .as_ref()
                .map(|pipelines| Solid::new(pipelines.bind(set, &self.config)));
        }
        swap(bound, &mut view.bound);
    }
}

impl thrum_render::contribution::FeatureDraw for CookedAssets {
    fn pass_owners(
        &self,
        _: thrum_render::timing::ContributedPass,
    ) -> thrum_render::timing::PassOwners {
        thrum_render::timing::PassOwners::system("cooked models")
    }

    fn draw_stages(&self) -> Vec<thrum_render::contribution::SceneDrawStage> {
        if self.config.meshes.is_empty()
            && self.config.skinned.is_empty()
            && self.config.crown_impostors.is_empty()
            && self.config.volume.is_none()
            && self.config.rows.is_none()
        {
            return Vec::new();
        }
        vec![thrum_render::contribution::SceneDrawStage::Opaque]
    }

    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(live) = &self.live
            && let Some(bound) = live.drawn()
        {
            let view_offset = live.tentative.map_or(0, |record| record.view_offset);
            let skin_draws = live.draw_pipelines().draw(
                bound,
                pass,
                live.mesh_override(),
                view_offset,
                !self.config.isolate_skin_draw,
            );
            live.skin_main_draws
                .set(live.skin_main_draws.get() + skin_draws);
            if let Some(copies) = &bound.instances {
                let dry = live.draw_pipelines().draws_dry();
                copies.draw(instances::stage::Camera::Main { dry }, pass);
            }
            live.draw_pipelines().end_scene_pass(bound, pass);
        }
    }

    fn shades(&self) -> bool {
        let bound = self.live.as_ref().and_then(|live| live.drawn());
        bound
            .and_then(|bound| bound.instances.as_ref())
            .is_some_and(|copies| copies.shades(None))
    }

    fn draw_shaded(&self, pass: &mut wgpu::RenderPass<'_>) {
        let bound = self.live.as_ref().and_then(|live| live.drawn());
        if let Some(copies) = bound.and_then(|bound| bound.instances.as_ref()) {
            copies.draw_shaded(None, pass);
        }
    }
}
impl thrum_render::contribution::FeatureLate for CookedAssets {
    fn draw_after_opaque(&self, _: usize, pass: &mut wgpu::RenderPass<'_>, _: &ContributionFrame) {
        if self.config.isolate_skin_draw
            && let Some(live) = &self.live
            && let Some(bound) = live.drawn()
            && let Some(skin) = &live.draw_pipelines().skin
        {
            let draws = skin.draw(&bound.skins, pass, live.draw_pipelines().draws_dry());
            live.skin_main_draws.set(live.skin_main_draws.get() + draws);
        }
    }
}
impl thrum_render::contribution::FeaturePicking for CookedAssets {
    fn draw_picked(&self, picked: &mut PickPass<'_, '_>) {
        let Some(live) = &self.live else { return };
        let Some(bound) = live.drawn() else { return };
        let view_offset = live.tentative.map_or(0, |record| record.view_offset);
        let draw = live.draw_pipelines();
        let placed = Thing::System("cooked models".into());
        picked.thing(placed, |pass| {
            let skins = !self.config.isolate_skin_draw;
            draw.draw(bound, pass, live.mesh_override(), view_offset, skins);
        });
        if let Some(copies) = &bound.instances {
            copies.draw_picked(draw.draws_dry(), picked);
        }
        draw.end_scene_pass(bound, picked.pass());
    }

    fn thing_bounds(&self, thing: &Thing) -> Option<ShadowBounds> {
        let Thing::Piece { system, key, .. } = thing else {
            return None;
        };
        let copies = self.live.as_ref()?.drawn()?.instances.as_ref()?;
        (*system == COPIES)
            .then(|| copies.copy_bounds(*key))
            .flatten()
    }
}
impl thrum_render::contribution::FeatureShadows for CookedAssets {
    fn ray_instances(&self, instances: &mut thrum_render::contribution::RayInstances<'_>) {
        if let Some(bound) = self.live.as_ref().and_then(Live::drawn) {
            bound.ray_instances(instances);
        }
    }

    fn draw_ambient_receivers(&self, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(live) = &self.live
            && let Some(bound) = live.drawn()
        {
            let view_offset = live.tentative.map_or(0, |record| record.view_offset);
            live.draw_pipelines().draw_ambient_receivers(
                bound,
                pass,
                live.mesh_override(),
                view_offset,
            );
            if let Some(skin) = &live.draw_pipelines().skin {
                skin.draw_receiver(&bound.skins, pass);
            }
            if let Some(copies) = &bound.instances {
                copies.draw(instances::stage::Camera::Receiver, pass);
            }
            live.draw_pipelines().end_scene_pass(bound, pass);
        }
    }

    fn shadow_bounds(&self) -> Option<ShadowBounds> {
        let bound = self.live.as_ref()?.drawn()?;
        bound
            .skins
            .iter()
            .filter_map(skin::draw::Instance::caster_bounds)
            .chain(
                bound
                    .instances
                    .as_ref()
                    .and_then(|copies| copies.shadow_bounds()),
            )
            .fold(bound.shadow_bounds, |all, next| {
                Some(all.map_or(next, |all| all.union(next)))
            })
    }

    fn caster_changes(&self, changes: &mut CasterChanges) {
        let Some(live) = &self.live else { return };
        let Some(bound) = live.drawn() else { return };
        // A publication takes over in the picture that draws it for the first time.
        if live.tentative.is_some_and(|tentative| tentative.swap) {
            let before = live.current.as_ref();
            let before = before.and_then(|(_, bound)| bound.as_deref());
            bound.published_casters(before, changes);
        } else {
            bound.caster_changes(changes);
        }
    }

    fn draw_shadow(&self, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_sun_casters(None, pass);
    }

    fn casters_beyond_rays(&self, boxes: &mut Vec<ShadowBounds>) {
        let Some(bound) = self.live.as_ref().and_then(Live::drawn) else {
            return;
        };
        boxes.extend(
            bound
                .skins
                .iter()
                .filter_map(skin::draw::Instance::caster_bounds),
        );
        if let Some(copies) = &bound.instances {
            copies.casters_beyond_rays(boxes);
        }
    }

    fn draw_lamp_shadow(&self, face: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        let Some(live) = &self.live else { return };
        let Some(bound) = live.drawn() else { return };
        let pipelines = live.draw_pipelines();
        // The scene's rays meet every rigid model where they shade its lamps.
        if !face.beyond_rays() {
            pipelines.draw_lamp_shadow(bound, pass, face);
        }
        if let Some(skin) = &pipelines.skin {
            skin.draw_shadow(&bound.skins, pass, None, Some(face));
        }
        if let Some(copies) = &bound.instances {
            copies.draw_shadow(None, Some(face), pass);
        }
    }

    fn draw_main_shadow(&self, cascade: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_sun_casters(Some(cascade), pass);
    }

    fn main_shadow_drew(&self) -> bool {
        self.live
            .as_ref()
            .is_some_and(|live| live.main_shadow_drew.get())
    }
}
impl thrum_render::contribution::FeatureCameras for CookedAssets {
    fn secondary_views_enabled(&self) -> bool {
        !self.config.meshes.is_empty()
            || !self.config.skinned.is_empty()
            || !self.config.crown_impostors.is_empty()
    }

    fn encode_secondary_upload(
        &mut self,
        _encoder: &mut wgpu::CommandEncoder,
        frame: &ContributionFrame,
        views: &[thrum_render::contribution::SecondaryViewFrame],
    ) {
        let reference_height_px = self.config.foliage_reference_height_px();
        if let Some(live) = self.live_for(frame) {
            live.secondary_views.extend_from_slice(views);
            if let Some(pipelines) = &live.pipelines {
                pipelines.stage_views(views);
                if let Some(bound) = live.drawn() {
                    pipelines.stage_secondary_foliage(bound, views, reference_height_px);
                }
            }
            live.sample_skins(frame);
        }
    }

    fn shades_secondary(&self, index: usize) -> bool {
        let bound = self.live.as_ref().and_then(|live| live.drawn());
        bound
            .and_then(|bound| bound.instances.as_ref())
            .is_some_and(|copies| copies.shades(Some(index)))
    }

    fn draw_secondary_shaded(&self, index: usize, pass: &mut wgpu::RenderPass<'_>) {
        let bound = self.live.as_ref().and_then(|live| live.drawn());
        if let Some(copies) = bound.and_then(|bound| bound.instances.as_ref()) {
            copies.draw_shaded(Some(index), pass);
        }
    }

    fn draw_secondary(&self, index: usize, pass: &mut wgpu::RenderPass<'_>) {
        if let Some(live) = &self.live
            && let Some(bound) = live.drawn()
        {
            live.draw_pipelines()
                .draw_view(bound, pass, index, live.mesh_override());
            if let Some(skin) = &live.draw_pipelines().skin {
                let draws = skin.draw_secondary(&bound.skins, pass, index);
                live.skin_secondary_draws
                    .set(live.skin_secondary_draws.get() + draws);
            }
            if let Some(copies) = &bound.instances {
                copies.draw(instances::stage::Camera::Secondary(index), pass);
            }
            live.draw_pipelines().end_view_pass(bound, pass, index);
        }
    }

    fn draw_secondary_shadow(
        &self,
        index: usize,
        cascade: &SecondaryShadowCascade,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        if let Some(live) = &self.live
            && let Some(bound) = live.drawn()
        {
            live.draw_pipelines()
                .draw_view_shadow(bound, pass, index, cascade);
            if let Some(skin) = &live.draw_pipelines().skin {
                let draws = skin.draw_shadow(&bound.skins, pass, Some(index), Some(cascade));
                live.skin_secondary_shadow_draws
                    .set(live.skin_secondary_shadow_draws.get() + draws);
            }
            if let Some(copies) = &bound.instances {
                copies.draw_shadow(Some(index), Some(cascade), pass);
            }
        }
    }
}
impl thrum_render::contribution::FeatureEffects for CookedAssets {
    fn effect_graph(&self) -> thrum_render::contribution::EffectGraph {
        use thrum_render::contribution::{
            AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, EffectCadence, EffectGraph,
        };
        if !self.config.isolate_skin_draw || self.config.skinned.is_empty() {
            return EffectGraph::default();
        }
        EffectGraph {
            after_opaque: vec![AfterOpaquePass {
                name: skin::draw::COST_PASS.into(),
                kind: AfterOpaqueKind::LitRender,
                cadence: EffectCadence::EveryFrame,
                accesses: Vec::new(),
                depth: false,
                write_depth: true,
                refraction: false,
                images: AfterOpaqueImages::None,
            }],
            ..EffectGraph::default()
        }
    }
}
impl thrum_render::contribution::FeatureQuality for CookedAssets {
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.foliage_quality.knobs().to_vec()
    }

    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        self.foliage_quality.set(name, value)
    }

    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        let before = self.foliage_quality.knobs()[0].value;
        let invalidation = self.foliage_quality.commit();
        let after = self.foliage_quality.knobs()[0].value;
        if after != before {
            #[expect(clippy::cast_precision_loss, reason = "a percentage of at most 400")]
            self.config.set_foliage_detail_scale(after as f32 / 100.0);
        }
        invalidation
    }

    fn reprepare_ready(&mut self) -> bool {
        // Rebuilding secondary surfaces retargets the accepted material. A
        // frame drawn with the built-in shader here would flash the fallback
        // across the entire mesh until validation completes in the browser.
        let Some(live) = &mut self.live else {
            return true;
        };
        self.material
            .frame_boundary(&mut live.material, (live.generation, self.epoch));
        live.material.is_some() || !self.material.restoring()
    }
}
impl FeatureEntry for CookedAssets {
    fn memory(&self) -> Vec<thrum_render::memory::MemoryHeld> {
        let owner = "cooked models";
        let Some((set, _)) = self.live.as_ref().and_then(|live| live.current.as_ref()) else {
            return vec![thrum_render::memory::MemoryHeld::unknown(
                owner,
                "no cooked content has been drawn yet",
            )];
        };
        let mut held = thrum_render::memory::MemoryTally::default();
        held.bytes("textures", set.texture_bytes());
        for skin in &set.skins {
            skin.skin.tally(&mut held);
        }
        if let Ok(stats) = self.stats.lock() {
            held.bytes("meshes", stats.mesh_buffer_bytes);
            held.bytes("upload staging", stats.staging_bytes);
        }
        vec![held.finish(
            owner,
            (!set.skins.is_empty()).then_some("pose buffers are not counted"),
        )]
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
        let prepared = self.stage_rebuild(surface);
        Ok(thrum_render::contribution::ContributionCandidate::new(
            self.passes(),
            self.effect_graph(),
            move |owner: &mut Self| owner.install_rebuild(prepared),
        ))
    }

    fn sprite_stage_refusal(&self) -> Option<String> {
        if let Some(placement) = self.config.meshes.first() {
            return Some(format!(
                "2D scene refuses mesh placement '{}'",
                placement.mesh
            ));
        }
        if let Some(placement) = &self.config.volume {
            return Some(format!(
                "2D scene refuses volume placement '{}'",
                placement.name
            ));
        }
        self.config
            .rows
            .as_ref()
            .and_then(|rows| rows.names.first())
            .map(|name| format!("2D scene refuses cooked mesh row '{name}'"))
    }

    fn rebuild_2d(
        &mut self,
        surface: &thrum_render::contribution::SpriteContributionSurface<'_>,
    ) -> Result<(), thrum_render::runtime::FrameError> {
        if let Some(reason) = self.sprite_stage_refusal() {
            return Err(thrum_render::runtime::FrameError::Scene(reason));
        }
        let generation = surface.capabilities.generation();
        if self.live.as_ref().is_some_and(|live| {
            live.residency.device() == surface.capabilities.key() && live.generation == generation
        }) {
            return Ok(());
        }
        let device = surface.capabilities.site();
        let loader = self.texture_loader(device, generation);
        self.lease.clear();
        self.live = None;
        self.config.retire_models();
        if let Ok(mut stats) = self.stats.lock() {
            (stats.drawn, stats.drawn_manifest_hash) = (None, None);
            stats.product_serial = None;
            stats.drawn_placements.clear();
            stats.resident_detail_bytes = 0;
            stats.resident_font_bytes = 0;
            stats.drawn_device_generation = None;
            stats.draw_path = None;
        }
        self.live = Some(self.start(
            loader,
            generation,
            surface.capabilities.pool().clone(),
            None,
        ));
        Ok(())
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: self
                .live
                .as_ref()
                .is_none_or(|live| live.pipelines.is_some()),
        }
    }

    fn rebuild(
        &mut self,
        surface: &SceneSurface<'_>,
    ) -> Result<(), thrum_render::runtime::FrameError> {
        self.rebuild_inner(surface)
    }

    fn encode_upload(&mut self, encoder: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let budget = self.config.upload_budget;
        if let Some(live) = self.live.as_mut() {
            live.forget_unsubmitted();
        }
        let Some(live) = self
            .live
            .as_mut()
            .filter(|live| live.generation == frame.generation)
        else {
            return;
        };
        // A newer fetched generation is prepared here, on the render thread, before the take.
        if let Some(remote) = live.remote.as_mut() {
            remote.prepare_newest(&live.mailbox, &live.stop);
        }
        // A frame boundary: the newest validated material replacement is drawn from this frame.
        self.material
            .frame_boundary(&mut live.material, (live.generation, self.epoch));
        // Material hooks read this frame's committed endpoint, whichever set it draws.
        if let Some(pipelines) = &live.pipelines {
            pipelines.write_clock(&frame.time);
        }
        // Newest publication wins; a superseded pending set is dropped with its staging.
        if !live.pending.as_ref().is_some_and(|pending| pending.ready)
            && let Some(set) = live.mailbox.take()
        {
            if let (Some(rows), Some(pending)) = (&self.config.rows, &live.pending) {
                rows.updates.cancel(pending.set.set.generation);
            }
            // A publication prepared behind a ready switch may reuse an older drawn
            // set. Never record its redundant destinations: the loader replans it
            // when the switch is submitted, on both native and remote feeds.
            live.pending = set
                .ok()
                .filter(|set| {
                    set.extends(live.current.as_ref().map(|(drawn, _)| &**drawn))
                        && set.set.demand.font_scale == self.config.font_scale()
                })
                .map(|set| Pending {
                    ready: false,
                    initial_ray_completion: None,
                    set,
                    first_copy: None,
                    frames: 0,
                    bound: None,
                });
            if self.config.has_fonts() {
                self.lease.prepare_font(
                    live.pending
                        .as_ref()
                        .and_then(|pending| font_candidate(&self.config.leased, &pending.set.set)),
                );
            }
            if let (Some(rows), Some(pending)) = (&self.config.rows, &live.pending) {
                // The entity arena already holds these rows, even before
                // the first set of placements becomes resident on this device.
                let shown = live
                    .ray_queue
                    .is_some()
                    .then(|| rows.shown.lock().ok())
                    .flatten();
                let current = shown.as_deref().map_or_else(
                    || {
                        live.current
                            .as_ref()
                            .map_or(&[][..], |(set, _)| set.rows.as_slice())
                    },
                    Vec::as_slice,
                );
                if let Err(error) = rows.prepare_publication(&pending.set.set, current) {
                    if let Ok(mut stats) = self.stats.lock() {
                        stats.errors.push(format!("mesh rows: {error}"));
                        stats.failures += 1;
                    }
                    pending.refuse_restore();
                    live.pending = None;
                }
            }
        }
        if let (Some(rows), Some(pending)) = (&self.config.rows, &live.pending)
            && let Some(thrum_render::synthetic::mesh_rows::MeshRowStatus::Refused { row, reason }) =
                rows.updates.status(pending.set.set.generation)
        {
            if let Ok(mut stats) = self.stats.lock() {
                stats.errors.push(format!(
                    "mesh row {} generation {}: {reason}",
                    rows.names.get(row).map_or("unknown", String::as_str),
                    pending.set.set.generation
                ));
                stats.failures += 1;
            }
            rows.updates.cancel(pending.set.set.generation);
            pending.refuse_restore();
            live.pending = None;
        }
        if let Some(pending) = live.pending.as_ref()
            && self.config.has_fonts()
        {
            let stamp = font_stamp(&pending.set.set);
            let refusal = self.lease.font_refusal(stamp);
            if refusal.is_some()
                || (!pending.ready && pending.set.set.demand.font_scale != self.config.font_scale())
            {
                if let Some(reason) = refusal {
                    if let Ok(mut stats) = self.stats.lock() {
                        stats.errors.push(reason);
                        stats.failures += 1;
                    }
                    pending.refuse_restore();
                }
                if let Some(rows) = &self.config.rows {
                    rows.updates.cancel(pending.set.set.generation);
                }
                live.pending = None;
                self.lease.prepare_font(None);
            }
        }
        // A set whose staging could not be filled never completes; the loader reported why.
        if live
            .pending
            .as_ref()
            .is_some_and(|pending| pending.set.upload.failed())
        {
            if let (Some(rows), Some(pending)) = (&self.config.rows, &live.pending) {
                rows.updates.cancel(pending.set.set.generation);
            }
            live.pending = None;
            self.lease.prepare_font(None);
        }
        #[cfg(feature = "draw-probe")]
        live.sun_caster_draws.get_mut().clear();
        let mut tentative = Tentative {
            view_offset: frame.view_uniform_offset,
            material: live.material.is_some(),
            ..Tentative::default()
        };
        if let Some(pending) = live.pending.as_mut() {
            if pending.ready {
                tentative.swap = true;
            } else {
                let recorded = pending.set.upload.encode(encoder, budget);
                tentative.swap = self.config.leased.is_empty()
                    && self.config.rows.is_none()
                    // Initial residency waits for its build submission to finish.
                    && !(live.ray_queue.is_some()
                        && live.current.is_none()
                        && pending.set.upload.has_ray_meshes())
                    && pending.set.upload.completes(recorded);
                tentative.recorded = Some(recorded);
            }
            if tentative.swap
                && let Some(pipelines) = &live.pipelines
            {
                pending.bind_once(pipelines, &self.config);
            }
        }
        live.tentative = Some(tentative);
        live.stage_foliage(
            encoder,
            frame,
            tentative.material,
            self.config.foliage_reference_height_px(),
        );
        if live.secondary_count == 0 {
            live.sample_skins(frame);
        }
        let meshed = live.drawn().is_some_and(draw::Bound::has_meshes);
        let history = live
            .drawn()
            .filter(|bound| bound.has_meshes())
            .map(|bound| {
                let frame = ContributionFrame {
                    view_id: thrum_render::history::RenderViewId::PRIMARY,
                    time: thrum_render::contribution::EffectTime {
                        epoch: 1,
                        timeline: 1,
                        tick: 0,
                        tick_duration: Duration::from_secs_f64(1.0 / 60.0),
                        alpha: 1.0,
                        display_phase: 1.0,
                        capture: false,
                    },
                    history_reset: frame.history_reset || tentative.material,
                    ..*frame
                };
                bound.select_views(&frame, self.config.rigid_culling);
                live.draw_pipelines().history(bound, &frame)
            });
        if let Some(tentative) = live.tentative.as_mut() {
            tentative.meshed = meshed;
            tentative.history = history.map(|(valid, _)| valid);
            tentative.lod_history_upload_bytes = history.map_or(0, |(_, bytes)| bytes);
        }
        if let Ok(mut stats) = self.stats.lock() {
            stats.recorded_frames += 1;
            stats.recorded_last_copy = tentative.recorded.and_then(|recorded| {
                let pending = live.pending.as_ref()?;
                (recorded.bytes > 0 && pending.set.upload.completes(recorded))
                    .then_some(pending.set.set.generation)
            });
            #[cfg(feature = "draw-probe")]
            {
                stats.recorded_material = live
                    .tentative
                    .filter(|tentative| tentative.material && tentative.meshed)
                    .and(live.material.as_ref())
                    .map(|held| held.serial);
            }
        }
    }

    fn computes(&self, frame: &ContributionFrame) -> bool {
        self.live
            .as_ref()
            .filter(|live| live.generation == frame.generation)
            .is_some_and(Live::computes)
    }

    fn encode_compute(&mut self, pass: &mut wgpu::ComputePass<'_>, frame: &ContributionFrame) {
        if let Some(live) = self.live_for(frame)
            && let Some(bound) = live.drawn()
        {
            if let Some(skin) = &live.draw_pipelines().skin {
                let dispatched = skin.skin_compute(&bound.skins, pass);
                live.skin_compute_dispatches
                    .set(live.skin_compute_dispatches.get() + dispatched);
                skin.select_far(&bound.skins, pass);
            }
            let culled = live.draw_pipelines().cull(bound, pass, frame);
            live.main_cull_dispatches
                .set(live.main_cull_dispatches.get() + culled);
            live.draw_pipelines()
                .cull_views(bound, pass, &live.secondary_views);
        }
    }

    fn encode_after_compute(&mut self, encoder: &mut wgpu::CommandEncoder) {
        let stats = Arc::clone(&self.stats);
        let Some(live) = self.live.as_mut() else {
            return;
        };
        let Some(bound) = live.drawn() else {
            return;
        };
        let Some(readback) = &live.readback else {
            return;
        };
        let counted = readback.record(encoder, bound, &stats);
        // The next frame's cull counts from zero.
        if let Some(visible) = &bound.visible {
            encoder.clear_buffer(visible, 0, None);
        }
        if let Some(tentative) = live.tentative.as_mut() {
            tentative.counted = counted;
        }
    }

    fn submitted(&mut self, history_advanced: bool) {
        let _ = self.submit_products(history_advanced);
    }

    fn submit_products(
        &mut self,
        history_advanced: bool,
    ) -> Option<thrum_render::device::ProductSerial> {
        let live = self.live.as_mut()?;
        if live.tentative.is_some() && live.drawn().is_some() {
            live.programs.submitted();
        }
        let view_path = if live.secondary_views.is_empty() {
            None
        } else {
            live.drawn()
                .filter(|bound| bound.has_meshes())
                .map(draw::Bound::view_path)
        };
        let (stages, indirect, direct) = live.drawn().map_or((0, 0, 0), draw::Bound::draw_counts);
        if history_advanced && let Some(bound) = live.drawn() {
            bound.commit_foliage();
        }
        let foliage = live
            .drawn()
            .and_then(|bound| live.draw_pipelines().foliage_observation(bound));
        let compute = live.culls();
        if let Some(bound) = live.drawn() {
            for skin in &bound.skins {
                skin.submitted(history_advanced);
            }
            if let Some(copies) = &bound.instances {
                copies.submitted(history_advanced);
            }
        }
        let tentative = live.tentative.take()?;
        let mut published = None;
        if let Some(total) = tentative.counted
            && let Some(readback) = &mut live.readback
        {
            readback.submitted(total);
        }
        if let Ok(mut stats) = self.stats.lock() {
            stats.submitted_frames += 1;
            let arriving = live.pending.as_ref();
            stats.arriving = arriving.map(|pending| pending.set.upload.fraction());
            let mut animation = live.animation;
            animation.skin_compute_dispatches = live.skin_compute_dispatches.get();
            animation.main_draws = live.skin_main_draws.get();
            animation.secondary_draws = live.skin_secondary_draws.get();
            animation.main_shadow_draws = live.skin_main_shadow_draws.get();
            animation.secondary_shadow_draws = live.skin_secondary_shadow_draws.get();
            stats.animation = animation;
            stats.instances = self.config.instances.as_ref().map(ModelInstances::stats);
            stats.last_frame_history = tentative.history;
            stats.mesh_lod_history_upload_bytes = tentative.lod_history_upload_bytes;
            stats.mesh_lods.clear();
            if let Some(bound) = live.drawn() {
                bound.report_lods(&mut stats.mesh_lods);
            }
            live.record_main_view(&mut stats);
            stats.mesh_stage_draws = stages;
            stats.indexed_indirect_draws = indirect;
            stats.indexed_direct_draws = direct;
            if let Some((draws, coverage)) = foliage {
                stats.foliage_draws = Some(draws);
                stats.foliage_coverage = coverage;
            } else {
                stats.foliage_draws = None;
                stats.foliage_coverage = None;
            }
            stats.meshlet_compute_cull = compute;
            #[cfg(feature = "draw-probe")]
            stats
                .sun_caster_draws
                .clone_from(live.sun_caster_draws.get_mut());
            // A 2D scene draws no mesh, so it has no pipelines and no clock.
            #[cfg(feature = "draw-probe")]
            if let Some(pipelines) = &live.pipelines {
                stats.submitted_clock_bits = pipelines.clock_bits();
            }
            stats.secondary_draw_paths.clear();
            if let Some(path) = view_path {
                stats
                    .secondary_draw_paths
                    .extend(live.secondary_views.iter().map(|view| (view.index, path)));
            }
        }
        let now = Instant::now();
        let initial_ray_queue = live.ray_queue.as_ref().filter(|_| live.current.is_none());
        if let (Some(recorded), Some(pending)) = (tentative.recorded, live.pending.as_mut()) {
            #[cfg(feature = "draw-probe")]
            if let Ok(mut stats) = self.stats.lock() {
                stats.submitted_ray_builds += pending.set.upload.ray_build_count(recorded);
            }
            pending.set.upload.commit(recorded);
            if !tentative.swap
                && pending.set.upload.completes(recorded)
                && self.lease.font_ready(font_stamp(&pending.set.set))
                && pending.initial_ray_upload_completed(initial_ray_queue)
                && self
                    .config
                    .rows
                    .as_ref()
                    .is_none_or(|rows| rows.updates.offer(pending.set.set.generation))
            {
                pending.ready = true;
                if self.config.rows.is_some() || !self.config.leased.is_empty() {
                    offer_leases(
                        &self.lease,
                        &self.config.leased,
                        &pending.set.set,
                        live.generation,
                    );
                }
            }
            pending.first_copy.get_or_insert(now);
            pending.frames += 1;
            if let Ok(mut stats) = self.stats.lock() {
                stats.max_frame_copy_bytes = stats.max_frame_copy_bytes.max(recorded.bytes);
                stats.last_frame_copy_bytes = recorded.bytes;
            }
        } else if let Ok(mut stats) = self.stats.lock() {
            stats.last_frame_copy_bytes = 0;
        }
        if tentative.swap
            && let Some(mut pending) = live.pending.take()
        {
            if let Some(bound) = &mut pending.bound {
                bound.submit_models();
            }
            let set = share_device(pending.set.set);
            self.lease.commit_font(font_stamp(&set));
            live.resident_tx.send(Arc::clone(&set)).ok();
            if let Some(remote) = live.remote.as_mut() {
                remote.confirm(&set);
            }
            let serial = live.residency.publish(&set);
            published = Some(serial);
            if let Ok(mut stats) = self.stats.lock() {
                set.report_publication(&mut stats, live.generation, serial);
                #[cfg(feature = "draw-probe")]
                if let Some(bound) = &pending.bound {
                    stats.probe_commands = bound.probe_commands();
                    stats.probe_resources = bound.probe_resources();
                    stats.probe_resources.1 |= live.readback.is_some();
                    stats.draw_residency = live.draw_pipelines().draw_residency(
                        bound,
                        &set,
                        live.readback.as_ref().map(|readback| &readback.buffer),
                    );
                }
                set.report_mesh_storage(&self.config.held(&set.demand.models).0, &mut stats);
                if !self.config.mesh_lods.is_empty()
                    && let Some(bound) = &pending.bound
                {
                    // The shared fallback normal, ORM and emissive texels are three RGBA8 texels.
                    stats.mesh_lod_material_bytes =
                        bound.lod_binding_bytes() + set.sampled_texture_bytes() + 12;
                    stats.staged_mesh_table_bytes = set.staged_mesh_table_bytes;
                }
                stats.swaps.push(SwapRecord {
                    mapped: set.all_mapped(),
                    generation: set.generation,
                    head_seen: pending.set.head_seen,
                    staged: pending.set.staged,
                    first_copy: pending.first_copy.unwrap_or(now),
                    swapped: now,
                    uploaded_bytes: pending.set.upload.total(),
                    upload_frames: pending.frames,
                    texture_profile: set.texture_profile,
                    volume_profile: set.volume_profile,
                    base_colour_formats: set.base_colour_formats(),
                    row_base_colours: set.row_base_colour_report(),
                });
            }
            if !set.row_base_colours.is_empty() || !set.skins.is_empty() {
                self.drawn_restore = Some((set.head, set.remote_generation.clone()));
            }
            live.install_set(&self.config, set, pending.bound);
        }
        // Whatever this frame drew is now in the scene's previous frame, unless the frame was a
        // capture, which leaves view history where it was.
        if history_advanced && let Some((_, Some(bound))) = &live.current {
            publish_ground(&self.stats, bound.accept_history());
        }
        // A hook and a set installed together are one publication.
        if tentative.material
            && tentative.meshed
            && live.install_hook(&self.material, history_advanced)
            && published.is_none()
        {
            let serial = live.residency.publish_material();
            if let Ok(mut stats) = self.stats.lock() {
                stats.product_serial = Some(serial);
            }
            published = Some(serial);
        }
        published
    }
}
