//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! GPU residency for cooked G5 products, drawn inside the prepared scene.
//!
//! [`CookedAssets`] is a [`FeatureEntry`]: a loader thread follows the store's `HEAD`, maps
//! and validates configured products, creates their destinations and fills a bounded staging
//! ring. The frame host records copies under one per-frame byte budget in its own encoder.
//! With placements alone it swaps the set in the frame that records its last copy. Configured
//! [`ProductLease`] readers defer that shared switch until the next frame after those copies
//! are submitted, independent of contribution order. The host culls meshlets and draws meshes with the scene's own fragment
//! shader (so they receive the scene's selected lighting) and the volume as a lit raymarch.
//!
//! Content identity survives device reconstruction: on a new device generation the loader is
//! restarted against the same store and products are mapped and staged again.
//!
//! [`MeshPlacement::model`] draws a model named by its file, with the materials that file gives
//! each part; [`MeshPlacement::new`] dresses a mesh in textures the caller names.
//!
//! A game may replace the meshes' material factors with one WGSL hook, reloaded explicitly through
//! [`CookedAssets::material`]; see [`MaterialReload`]. Without a hook nothing changes.
//!
//! A [`CookedSource::Remote`] feed of generations fetched by `thrum_asset::DevClient` (the
//! browser has no store to map and no loader thread) is prepared on the render thread: when the
//! contribution starts, and at the next upload after each [`RemoteFeed::publish`]. Products the
//! drawn set already holds are reused; the rest go through the same staging and swap.

// Whether a list of pipelines may be sent to another thread is asked through every type of a device.
#![recursion_limit = "256"]
mod config;
mod contribution;
mod device;
mod draw;
mod draw_path;
mod stats;
pub use config::{CookedConfig, DEFAULT_UPLOAD_BUDGET, FoliageCulling, RigidCulling};
use device::{IDLE, MAPPED, MAPPING, share_device};
pub use draw_path::CookedDrawPath;
use stats::publish_ground;
pub use stats::{CookedStats, InstanceStats, PlacementProducts, SwapRecord};
#[cfg(not(target_arch = "wasm32"))]
mod drawn;
#[cfg(feature = "fault-probe")]
mod fault;
mod instances;
mod lease;
#[cfg(feature = "fault-probe")]
pub use config::LoaderDrain;
#[cfg(feature = "fault-probe")]
pub use fault::FaultProbe;
pub use instances::ModelInstances;
pub use instances::list::{
    COPIES, InstanceClip, InstanceClips, InstanceLook, InstancePose, InstancedModel, ModelInstance,
};
mod load;
mod lod;
mod material;
mod mesh_stages;
pub mod mesh_upload;
mod placement;
mod ray_mesh;
pub mod records;
pub mod rows;
pub mod shaded;
mod skin;
mod staging;
pub use skin::{
    AnimationSample, AnimationStats, ClipSample, DeformedVertex, MAX_LIMB_REACHES,
    SkinnedPlacement, SkinningCapabilities, SkinningFallback, SkinningFramePlan,
    SkinningInstancePlan, SkinningPath, SkinningRequest, SkinningSelection, has_recorded_win,
};
pub use thrum_animation::{Ground, GroundHit, Label, Published, Support};
pub use thrum_asset::animation::LimbReach;

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::Duration;
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

use thrum_asset::RemoteGeneration;
use thrum_render::contribution::{
    CasterChanges, ContributionFrame, ContributionPasses, FeatureEntry, QualityError,
    QualityInvalidation, QualityKnob, QualitySettings, SceneSurface, SecondaryShadowCascade,
    ShadowBounds,
};
use thrum_render::pick::{PickPass, Thing};
use thrum_render::solid::Solid;

use ray_mesh::RayDemand;

/// Name of the quality knob that scales every foliage detail range, in percent of the reference
/// view height ([`CookedConfig::set_foliage_detail_scale`]).
pub const FOLIAGE_DETAIL_KNOB: &str = "foliage-detail-percent";

/// The foliage detail knob: an explicit setting a quality preset or the player changes. It has
/// no governor steps, so automatic frame-time adaptation (which changes render scale instead)
/// never moves a plant's detail boundaries, and it invalidates no history.
fn foliage_quality(scale: f32) -> QualitySettings {
    const RANGE: std::ops::RangeInclusive<u32> = 25..=400;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "a validated positive scale, clamped into the knob's range"
    )]
    let value = ((scale * 100.0).round().clamp(25.0, 400.0)) as u32;
    QualitySettings::new(vec![QualityKnob {
        name: FOLIAGE_DETAIL_KNOB.into(),
        effect: "foliage detail range, percent of the 720-pixel reference view height",
        value,
        range: RANGE,
        invalidation: QualityInvalidation::None,
        governor_steps: None,
    }])
    .expect("one valid knob")
}

#[cfg(not(target_arch = "wasm32"))]
pub use drawn::{
    AwaitDrawnError, DRAWN_DEADLINE, Drawn, Progress, await_content, await_drawn,
    await_drawn_on_surface, cooked_failure_baseline, cooked_progress, draw_endpoint,
    draw_surface_endpoint,
};
pub use lease::{FontCandidate, FontScale, LeaseRequest, LentProduct, LentSet, ProductLease};
pub mod ground;
pub use lod::{MeshLod, MeshLodSample};
pub use material::{
    MaterialDiagnostic, MaterialHook, MaterialOutcome, MaterialReadError, MaterialReload,
    ReloadTiming,
};
mod foliage;
pub mod wood;
pub use foliage::{
    CrownDetail, CrownImpostorBatch, CrownView, CrownViewTable, CrownViewTableError,
    DEFAULT_CROSSOVER_FRACTION, DEFAULT_DISPERSION, DerivedPlant, DerivedStand, DetailThresholds,
    ExclusionBand, FOLIAGE_REFERENCE_HEIGHT_PX, FoliageBatch, FoliageBatchDraws,
    FoliageColourError, FoliageCoverage, FoliageDetailBand, FoliageDraws, FoliageInstance,
    FoliageStagingStats, FoliageViewDraws, FoliageWind, MAX_CROWN_VIEWS, MAX_DISPLACEMENT_PER_MPS,
    MAX_WIND_SPEED_MPS, PlantKind, PlantingSample, SeededStandConfig, TERMINAL_FADE,
    derive_placements, plant_phase, projected_height_px, select_detail, select_octahedral_triangle,
    wind_displacement_bound,
};
pub use placement::{
    CookedMaterial, MeshPlacement, PlacementError, PlacementFault, VolumePlacement,
};
pub use staging::{COPY_UNIT, STAGING_CHUNKS};

pub use thrum_render::products::{
    CookedSource, RemoteFeed, profile_choice, texture_profiles, volume_profiles, wgpu_format,
};

/// Loader thread and channels for one device generation.
struct Live {
    residency: load::residency::Residency,
    #[cfg(feature = "draw-probe")]
    sun_caster_draws: std::cell::RefCell<Vec<usize>>,
    generation: u64,
    /// Set where the device builds structures of the meshes, which the first drawing waits for.
    ray_queue: Option<wgpu::Queue>,
    rays: RayDemand,
    stop: Arc<AtomicBool>,
    /// The loader's shared observations, so retirement can fence its last writes.
    stats: Arc<Mutex<CookedStats>>,
    loader: Option<JoinHandle<()>>,
    #[cfg(feature = "fault-probe")]
    retired_loaders: Option<Sender<JoinHandle<()>>>,
    /// Remote feed prepared on the render thread, instead of a loader thread.
    remote: Option<load::remote::Remote>,
    /// Newest staged set not yet taken by the render thread.
    mailbox: Arc<load::Mailbox>,
    resident_tx: Sender<Arc<load::resident::ResidentSet>>,
    programs: thrum_render::device::PipelineResidency,
    pipelines: Option<Solid<draw::Pipelines>>,
    secondary_views: Vec<thrum_render::contribution::SecondaryViewFrame>,
    animation: AnimationStats,
    skin_compute_dispatches: std::cell::Cell<usize>,
    main_cull_dispatches: std::cell::Cell<usize>,
    skin_main_draws: std::cell::Cell<usize>,
    skin_secondary_draws: std::cell::Cell<usize>,
    skin_main_shadow_draws: std::cell::Cell<usize>,
    /// The last main Sun layer call encoded at least one caster draw.
    main_shadow_drew: std::cell::Cell<bool>,
    skin_secondary_shadow_draws: std::cell::Cell<usize>,
    secondary_count: usize,
    pending: Option<Pending>,
    current: Option<(Arc<load::resident::ResidentSet>, Option<Solid<draw::Bound>>)>,
    readback: Option<Readback>,
    /// What this frame's encoder recorded, committed only by `submitted`.
    tentative: Option<Tentative>,
    /// A validated material replacement, drawn from the next frame and promoted by the first
    /// submission whose frame recorded a resident cooked mesh with it; held as ready until then.
    material: Option<material::Eligible>,
}

/// A publication being uploaded. Its committed copy progress lives in `set.upload`.
struct Pending {
    /// Last copy committed in an earlier submission. Immutable until the switch submits.
    ready: bool,
    /// Completion of the initial upload, owned by this pending set alone.
    initial_ray_completion: Option<Arc<AtomicBool>>,
    set: load::PendingSet,
    first_copy: Option<Instant>,
    frames: u32,
    /// Bindings for the frame that records its last copies (kept if that frame is discarded).
    bound: Option<Solid<draw::Bound>>,
}

impl Pending {
    /// A discarded switch keeps its bindings and private pipelines for the retry.
    fn bind_once(&mut self, pipelines: &draw::Pipelines, config: &CookedConfig) {
        self.bound
            .get_or_insert_with(|| Solid::new(pipelines.bind_set(&self.set.set, config)));
    }

    fn refuse_restore(&self) {
        if let Some(attempt) = &self.set.restore {
            attempt.refuse();
        }
    }

    fn initial_ray_upload_completed(&mut self, queue: Option<&wgpu::Queue>) -> bool {
        let Some(queue) = queue.filter(|_| self.set.upload.has_ray_meshes()) else {
            return true;
        };
        self.initial_ray_completion
            .get_or_insert_with(|| {
                let completed = Arc::new(AtomicBool::new(false));
                let signal = Arc::clone(&completed);
                queue.on_submitted_work_done(move || signal.store(true, Ordering::Release));
                completed
            })
            .load(Ordering::Acquire)
    }
}

/// One frame's recording.
#[derive(Clone, Copy, Default)]
struct Tentative {
    view_offset: u32,
    recorded: Option<staging::Recorded>,
    /// This frame draws the pending set and commits it if submitted.
    swap: bool,
    /// The cull count was copied out in this frame, of this many meshlets.
    counted: Option<u32>,
    /// The meshes' history flag this frame.
    history: Option<bool>,
    lod_history_upload_bytes: u64,
    /// This frame draws the held material replacement.
    material: bool,
    /// This frame records draws of at least one resident cooked mesh (whose cull may still leave
    /// every primitive undrawn).
    meshed: bool,
}

/// Non-blocking copy-out of the cull's visible count: copy in a submitted frame, map after that
/// submission, read whenever the map completes. Never waits.
struct Readback {
    buffer: wgpu::Buffer,
    state: Arc<AtomicU8>,
    /// Meshlets culled in the submitted frame whose count is mapping, so a count read after a
    /// swap is paired with the set it counted.
    total: u32,
}

impl Readback {
    fn new(device: &wgpu::Device) -> Self {
        Self {
            buffer: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cooked visible readback"),
                size: 4,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            }),
            state: Arc::new(AtomicU8::new(IDLE)),
            total: 0,
        }
    }

    /// Read a completed map, then copy this frame's count when the buffer is free.
    fn record(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        bound: &draw::Bound,
        stats: &Mutex<CookedStats>,
    ) -> Option<u32> {
        if self.state.load(Ordering::Acquire) == MAPPED {
            let visible = self
                .buffer
                .get_mapped_range(..)
                .ok()
                .and_then(|bytes| bytes.get(..4).and_then(|word| word.try_into().ok()))
                .map(u32::from_le_bytes);
            self.buffer.unmap();
            if let (Some(visible), Ok(mut stats)) = (visible, stats.lock()) {
                stats.visible_meshlets = Some((visible, self.total));
            }
            self.state.store(IDLE, Ordering::Release);
        }
        if self.state.load(Ordering::Acquire) != IDLE {
            return None;
        }
        encoder.copy_buffer_to_buffer(bound.visible.as_ref()?, 0, &self.buffer, 0, 4);
        Some(bound.meshlets())
    }

    /// The frame holding the copy was submitted: map after it completes.
    fn submitted(&mut self, total: u32) {
        self.total = total;
        self.state.store(MAPPING, Ordering::Release);
        let state = Arc::clone(&self.state);
        self.buffer
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| {
                state.store(
                    if result.is_ok() { MAPPED } else { IDLE },
                    Ordering::Release,
                );
            });
    }
}

impl Drop for Live {
    fn drop(&mut self) {
        // Never block the render thread on the loader: wake it and let it exit on its own after
        // whatever product it is preparing; it owns nothing the next generation needs.
        load::retire(&self.stats, &self.stop);
        if let Some(loader) = self.loader.take() {
            loader.thread().unpark();
            #[cfg(feature = "fault-probe")]
            if let Some(retired) = &self.retired_loaders {
                drop(retired.send(loader));
            }
        }
    }
}

impl Live {
    /// Publish loans only for the set that crossed the submission boundary. Spare and
    /// abandoned bindings must leave the visible model list alone.
    fn install_set(
        &mut self,
        config: &CookedConfig,
        set: Arc<load::resident::ResidentSet>,
        bound: Option<Solid<draw::Bound>>,
    ) {
        if let Some(rows) = &config.rows
            && let Ok(mut shown) = rows.shown.lock()
        {
            shown.clone_from(&set.rows);
        }
        if let Some(copies) = bound.as_ref().and_then(|bound| bound.instances.as_ref()) {
            copies.publish(Arc::clone(&set.demand.models), self.residency.device());
        }
        self.current = Some((set, bound));
    }

    /// A submitted mesh installs its held hook. Captures leave motion
    /// history cold even if the hook restored an accepted surface.
    fn install_hook(&mut self, reload: &MaterialReload, history_advanced: bool) -> bool {
        let Some(hook) = self.material.take() else {
            return false;
        };
        if let Some(pipelines) = &mut self.pipelines {
            pipelines.install_mesh(hook.pipeline.pipelines().clone());
        }
        let replaced = reload.promote(hook);
        if !history_advanced && let Some(bound) = self.drawn() {
            bound.continued.set(false);
            bound.reset_foliage_history();
        }
        replaced
    }

    fn draw_pipelines(&self) -> &draw::Pipelines {
        self.pipelines.as_ref().expect("bound 3D draw pipelines")
    }

    /// The set this frame draws, including a pending publication at its switch.
    fn drawn(&self) -> Option<&draw::Bound> {
        if self.tentative.is_some_and(|tentative| tentative.swap) {
            self.pending
                .as_ref()
                .and_then(|pending| pending.bound.as_deref())
        } else {
            self.current
                .as_ref()
                .and_then(|(_, bound)| bound.as_deref())
        }
    }

    /// Commit the drawn set's main-view rigid work and this frame's main cull dispatches.
    fn record_main_view(&self, stats: &mut CookedStats) {
        let rigid = self.drawn().map(draw::Bound::rigid_main_view);
        rigid
            .unwrap_or_default()
            .record(stats, self.main_cull_dispatches.get());
    }

    fn culls(&self) -> bool {
        self.drawn()
            .is_some_and(|bound| bound.culls(&self.secondary_views))
    }

    fn selects_far(&self) -> bool {
        self.pipelines
            .as_ref()
            .is_some_and(|pipelines| pipelines.skin.is_some())
            && self.drawn().is_some_and(draw::Bound::selects_far)
    }

    fn skins_compute(&self) -> bool {
        self.pipelines
            .as_ref()
            .and_then(|pipelines| pipelines.skin.as_ref())
            .is_some_and(skin::draw::Pipelines::uses_compute_skinning)
            && self.drawn().is_some_and(draw::Bound::skins_compute)
    }

    fn computes(&self) -> bool {
        self.culls() || self.selects_far() || self.skins_compute()
    }

    /// Forget a recording that was never submitted, so a later submission cannot commit it.
    fn forget_unsubmitted(&mut self) {
        self.tentative = None;
        self.secondary_views.clear();
        self.reset_skin_counters();
    }

    fn reset_skin_counters(&self) {
        self.skin_compute_dispatches.set(0);
        self.main_cull_dispatches.set(0);
        self.skin_main_draws.set(0);
        self.skin_secondary_draws.set(0);
        self.skin_main_shadow_draws.set(0);
        self.skin_secondary_shadow_draws.set(0);
    }

    fn stage_foliage(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &ContributionFrame,
        material_reset: bool,
        reference_px: f32,
    ) {
        let Some(bound) = self.drawn() else { return };
        let mut frame = *frame;
        frame.history_reset |= material_reset;
        self.draw_pipelines()
            .stage_foliage(bound, &frame, encoder, reference_px);
    }

    /// Stage the copies and skins once all the cameras of this picture are known.
    fn sample_skins(&mut self, frame: &ContributionFrame) {
        self.animation = self.drawn().map_or_else(AnimationStats::default, |bound| {
            self.draw_pipelines()
                .sample_instances_and_skins(bound, frame, &self.secondary_views)
        });
    }

    /// The material replacement this frame draws instead of the accepted mesh pipeline.
    fn mesh_override(&self) -> Option<&material::MeshPipelines> {
        self.tentative
            .filter(|tentative| tentative.material)
            .and(self.material.as_ref())
            .map(|eligible| eligible.pipeline.pipelines())
    }
}

/// Explicitly enabled command controls for the cooked-draw qualification binary.
/// This module is absent from ordinary builds.
#[cfg(feature = "draw-probe")]
pub mod draw_probe;
#[cfg(feature = "draw-probe")]
mod sampled_bytes;

struct PreparedCooked {
    pool: thrum_render::device::DevicePool,
    target: material::Target,
    programs: thrum_render::device::PipelineResidency,
    pipelines: Solid<draw::Pipelines>,
    readback: Option<Readback>,
    current: Option<(Arc<load::resident::ResidentSet>, Solid<draw::Bound>)>,
    loader: Option<load::Loader>,
    reuse_live: bool,
    retiring_rays: bool,
    indexed_path: CookedDrawPath,
    fallback: Option<String>,
    recipe: thrum_render::capabilities::Recipe,
    generation: u64,
    secondary_count: usize,
    ray_queue: Option<wgpu::Queue>,
    rays: RayDemand,
}

/// Cooked products drawn in the scene. Attach with
/// `RenderWorld::set_scene_contribution(Box::new(assets))`.
pub struct CookedAssets {
    slot: thrum_render::contribution::FeatureSlot,
    lease: ProductLease,
    #[cfg(feature = "draw-probe")]
    draw_probe: Option<draw_probe::Probe>,
    config: CookedConfig,
    stats: Arc<Mutex<CookedStats>>,
    live: Option<Live>,
    // CPU source of the last submitted textured row or skinned publication, retained across
    // device loss even if the feed or on-disk HEAD has already moved on.
    drawn_restore: Option<(thrum_asset::Head, Option<Arc<RemoteGeneration>>)>,
    /// The accepted material hook and every reload request.
    material: MaterialReload,
    /// Scene surfaces rebuilt for; a material candidate is bound to one.
    epoch: u64,
    /// The foliage detail knob.
    foliage_quality: QualitySettings,
}

/// The tier sources of every banded foliage placement and crown impostor batch, in order.
pub(crate) fn foliage_tier_sources(
    config: &CookedConfig,
) -> impl Iterator<Item = (usize, &[FoliageInstance], foliage::TierSource)> {
    let geometry = config
        .meshes
        .iter()
        .enumerate()
        .filter_map(|(index, placement)| {
            let batch = placement.foliage.as_ref()?;
            let band = placement.foliage_detail?;
            Some((
                index,
                batch.instances.as_slice(),
                foliage::TierSource::Geometry {
                    band,
                    crossover_px: placement.foliage_crossover_px,
                    dispersion: placement.foliage_dispersion,
                },
            ))
        });
    let impostors = config
        .crown_impostors
        .iter()
        .enumerate()
        .map(|(index, batch)| {
            (
                config.meshes.len() + index,
                batch.instances.as_slice(),
                foliage::TierSource::Impostor {
                    max_proj_px: batch.max_proj_px,
                    hysteresis_px: batch.hysteresis_px,
                    transition_band_px: batch.transition_band_px,
                    crown_height_m: batch.view_table.crown_height_m(),
                    crown_pivot_y_m: batch.view_table.pivot_m[1],
                },
            )
        });
    geometry.chain(impostors)
}

/// Refuse a foliage detail scale, crossover, dispersion or crown reference the tiers cannot use.
fn check_foliage_tiers(config: &CookedConfig) -> Result<(), PlacementError> {
    let scale = config.foliage_detail_scale();
    let name = |index: usize| {
        config.meshes.get(index).map_or_else(
            || {
                config.crown_impostors[index - config.meshes.len()]
                    .species
                    .clone()
            },
            |placement| placement.mesh.clone(),
        )
    };
    if !(scale.is_finite() && scale > 0.0) {
        return Err(PlacementError {
            index: 0,
            mesh: config
                .meshes
                .first()
                .map_or_else(Default::default, |m| m.mesh.clone()),
            fault: PlacementFault::FoliageDetailScale(scale),
        });
    }
    for (index, batch) in config.crown_impostors.iter().enumerate() {
        if let Err(foliage::TierFault::Crossover(value)) =
            foliage::check_transition_band(batch.transition_band_px)
        {
            return Err(PlacementError {
                index: config.meshes.len() + index,
                mesh: batch.species.clone(),
                fault: PlacementFault::FoliageCrossover(value),
            });
        }
    }
    let sources: Vec<_> = foliage_tier_sources(config).collect();
    if let Err((batch, fault)) =
        foliage::TierIndex::build(sources.iter().map(|&(_, plants, source)| (plants, source)))
    {
        let index = sources[batch].0;
        return Err(PlacementError {
            index,
            mesh: name(index),
            fault: match fault {
                foliage::TierFault::CrownReference(id) => PlacementFault::CrownReference(id),
                foliage::TierFault::Crossover(value) => PlacementFault::FoliageCrossover(value),
                foliage::TierFault::Dispersion(value) => PlacementFault::FoliageDispersion(value),
            },
        });
    }
    Ok(())
}

impl CookedAssets {
    /// Connect cooked entity rows before attaching the contribution to a host.
    /// # Errors
    /// Refuses a row reader attached after GPU preparation began.
    pub fn with_rows(mut self, rows: rows::CookedRows) -> Result<Self, rows::CookedRowError> {
        if self.live.is_some() {
            return Err(rows::CookedRowError::Missing(
                "rows must precede preparation".into(),
            ));
        }
        self.config.rows = Some(rows);
        Ok(self)
    }

    /// Prepare; nothing runs until the frame host first rebuilds it for a scene.
    ///
    /// # Errors
    /// Refuses invalid placement transforms and detail normal settings, naming the placement,
    /// the cause and the fix.
    pub fn new(mut config: CookedConfig) -> Result<Self, PlacementError> {
        if let Some(list) = &config.instances {
            // They come last: a list finds its models from the end.
            let (meshes, skins) = list.residents();
            config.meshes.extend(meshes);
            config.skinned.extend(skins);
        }
        for (index, placement) in config.meshes.iter().enumerate() {
            placement.check(index)?;
            if let Some(batch) = &placement.foliage {
                let [x, z] = batch.wind;
                if batch.wind_mask.is_empty()
                    || batch.instances.is_empty()
                    || batch.instances.len() > 65_536
                    || !x.hypot(z).is_finite()
                    || x.hypot(z) > 12.0
                    || batch
                        .instances
                        .iter()
                        .any(|plant| MeshPlacement::for_plant(plant).check(index).is_err())
                {
                    return Err(PlacementError {
                        index,
                        mesh: placement.mesh.clone(),
                        fault: PlacementFault::InvalidFoliage,
                    });
                }
                if !config.leased.iter().any(|request| {
                    request.name == batch.wind_mask
                        && request.dimension == wgpu::TextureDimension::D2
                }) {
                    config.leased.push(LeaseRequest {
                        name: batch.wind_mask.clone(),
                        dimension: wgpu::TextureDimension::D2,
                    });
                }
            }
        }
        for (impostor_index, batch) in config.crown_impostors.iter().enumerate() {
            let [x, z] = batch.wind;
            if batch.colour_atlas.is_empty()
                || batch.data_atlas.is_empty()
                || batch.instances.is_empty()
                || batch.instances.len() > 65_536
                || !x.hypot(z).is_finite()
                || x.hypot(z) > MAX_WIND_SPEED_MPS
                || batch.instances.iter().any(|plant| {
                    MeshPlacement::for_plant(plant)
                        .check(impostor_index)
                        .is_err()
                })
            {
                return Err(PlacementError {
                    index: config.meshes.len() + impostor_index,
                    mesh: batch.species.clone(),
                    fault: PlacementFault::InvalidFoliage,
                });
            }
            for atlas_name in [&batch.colour_atlas, &batch.data_atlas] {
                if !config.leased.iter().any(|request| {
                    request.name == *atlas_name && request.dimension == wgpu::TextureDimension::D2
                }) {
                    config.leased.push(LeaseRequest {
                        name: atlas_name.clone(),
                        dimension: wgpu::TextureDimension::D2,
                    });
                }
            }
        }
        for (index, placement) in config.skinned.iter().enumerate() {
            placement.geometry.check(config.meshes.len() + index)?;
        }
        check_foliage_tiers(&config)?;
        let config_scale = config.foliage_detail_scale();
        if !config.mesh_lods.is_empty() {
            let mut used = vec![false; config.meshes.len()];
            let layout = ground::valid_layout(&config.mesh_lods, &config.ground_layout);
            for (surface, group) in config.mesh_lods.iter().enumerate() {
                if config.draw_path == CookedDrawPath::MeshStages
                    || !layout
                    || !group.valid()
                    || group
                        .levels
                        .iter()
                        .map(|&(index, _)| index)
                        .chain(
                            config
                                .ground_layout
                                .get(surface)
                                .into_iter()
                                .flat_map(|layout| layout.stitches.iter())
                                .map(|stitch| stitch.placement),
                        )
                        .any(|index| {
                            config
                                .meshes
                                .get(index)
                                .is_none_or(|mesh| mesh.foliage.is_some())
                                || used
                                    .get_mut(index)
                                    .is_none_or(|used| std::mem::replace(used, true))
                        })
                {
                    return Err(PlacementError {
                        index: group.levels.first().map_or(0, |&(index, _)| index),
                        mesh: String::new(),
                        fault: PlacementFault::InvalidLevels,
                    });
                }
            }
        }
        Ok(Self {
            slot: thrum_render::contribution::FeatureSlot::Models,
            lease: ProductLease::default(),
            config,
            #[cfg(feature = "draw-probe")]
            draw_probe: None,
            stats: Arc::new(Mutex::new(CookedStats::default())),
            live: None,
            material: MaterialReload::new(),
            epoch: 0,
            drawn_restore: None,
            foliage_quality: foliage_quality(config_scale),
        })
    }

    /// Prepare a separate model set with its own material reloads. A scene can
    /// contain several of these alongside the replaceable [Models](thrum_render::contribution::FeatureSlot::Models)
    /// member created by [Self::new].
    ///
    /// # Errors
    /// Refuses the same invalid configurations as [Self::new].
    pub fn additional(config: CookedConfig) -> Result<Self, PlacementError> {
        let mut assets = Self::new(config)?;
        assets.slot = thrum_render::contribution::FeatureSlot::Additional;
        Ok(assets)
    }

    /// Attach probe-only commands before the contribution is prepared.
    /// # Errors
    /// Refuses mismatched placement coverage or a control attached after preparation.
    #[cfg(feature = "draw-probe")]
    pub fn with_draw_probe(
        mut self,
        probe: draw_probe::Probe,
    ) -> Result<Self, draw_probe::DrawProbeError> {
        probe.validate(self.config.meshes.len())?;
        if self.live.is_some() {
            return Err(draw_probe::DrawProbeError::AlreadyPrepared);
        }
        self.draw_probe = Some(probe);
        Ok(self)
    }

    /// Explicit reloads of the meshes' material hook. Without a request the meshes draw the
    /// built-in material, exactly as they would without this handle.
    pub fn material(&self) -> MaterialReload {
        self.material.clone()
    }

    /// Shared observations.
    pub fn stats(&self) -> Arc<Mutex<CookedStats>> {
        Arc::clone(&self.stats)
    }

    /// Read-only products named by `CookedConfig::leased`, for other contributions.
    pub fn lease(&self) -> ProductLease {
        self.lease.clone()
    }

    fn prepare_loader(
        &self,
        surface: &SceneSurface<'_>,
        pipelines: &draw::Pipelines,
    ) -> load::Loader {
        let mut loader = self.texture_loader(surface.device, surface.generation);
        loader.rays = RayDemand::of(surface);
        #[cfg(all(feature = "draw-probe", target_os = "macos"))]
        {
            loader.ray_build_probe.clone_from(&surface.ray_build_probe);
        }
        loader.indirect = pipelines.indexed_path == CookedDrawPath::Indirect
            || (!surface.secondary_surfaces.is_empty()
                && CookedDrawPath::select(surface.downlevel) == CookedDrawPath::Indirect);
        loader.mesh_stage_limits = pipelines.uses_mesh_stages().then(|| surface.limits.clone());
        loader
    }

    fn texture_loader(&self, device: &wgpu::Device, generation: u64) -> load::Loader {
        let features = device.features();
        load::Loader {
            rays: RayDemand::Nothing,
            #[cfg(all(feature = "draw-probe", target_os = "macos"))]
            ray_build_probe: None,
            indirect: false,
            mesh_stage_limits: None,
            device: device.clone(),
            ring: staging::StagingRing::new(
                device,
                self.config.upload_budget,
                Arc::clone(&self.stats),
                #[cfg(feature = "fault-probe")]
                self.config.fault.clone(),
            ),
            config: self.config.clone(),
            choice: profile_choice(
                generation,
                features,
                self.config.texture_preference.as_deref(),
            ),
            stats: Arc::clone(&self.stats),
        }
    }

    fn start(
        &self,
        loader: load::Loader,
        generation: u64,
        pool: thrum_render::device::DevicePool,
        mut draw: Option<PreparedCooked>,
    ) -> Live {
        if let Ok(mut stats) = self.stats.lock() {
            stats.profile_choice = Some(loader.choice.clone());
        }
        let programs = draw
            .as_mut()
            .map_or_default(|draw| std::mem::take(&mut draw.programs));
        let (ray_queue, rays, pipelines, secondary_count, current, readback) =
            draw.map_or((None, RayDemand::Nothing, None, 0, None, None), |draw| {
                (
                    draw.ray_queue,
                    draw.rays,
                    Some(draw.pipelines),
                    draw.secondary_count,
                    draw.current.map(|(set, bound)| (set, Some(bound))),
                    draw.readback,
                )
            });
        // Only accepted preparations may start consuming loader or upload progress.
        let mailbox = share_device(load::Mailbox::default());
        let posting = Arc::clone(&mailbox);
        let (resident_tx, resident_rx) = channel();
        let stop = Arc::new(AtomicBool::new(false));
        let residency = load::residency::Residency::new(pool, &loader);
        let confirmed = current.as_ref().map_or_else(
            || residency.start(),
            |(set, _)| load::resident::Confirmed::for_set(set),
        );
        let mut remote = None;
        let handle = match &self.config.source {
            #[cfg(target_arch = "wasm32")]
            CookedSource::Store(_) => {
                drop((posting, resident_rx, confirmed));
                loader.fail(&stop, "the browser has no store loader thread");
                None
            }
            #[cfg(not(target_arch = "wasm32"))]
            CookedSource::Store(_) => {
                let stopping = Arc::clone(&stop);
                let restore = self
                    .drawn_restore
                    .as_ref()
                    .map(|(head, _)| load::RestoreAttempt::new(*head));
                let handle = std::thread::Builder::new()
                    .name("thrum-cooked-loader".into())
                    .spawn(move || {
                        loader.run(&posting, &resident_rx, &stopping, confirmed, restore);
                    })
                    .ok();
                if handle.is_none()
                    && let Ok(mut stats) = self.stats.lock()
                {
                    stats
                        .errors
                        .push("cooked loader thread failed to start".into());
                }
                handle
            }
            CookedSource::Remote(feed) => {
                let retained = self
                    .drawn_restore
                    .as_ref()
                    .and_then(|(_, source)| source.clone());
                remote = Some(load::remote::Remote::new(
                    loader,
                    feed.clone(),
                    confirmed,
                    retained,
                ));
                None
            }
        };
        Live {
            residency,
            #[cfg(feature = "draw-probe")]
            sun_caster_draws: std::cell::RefCell::default(),
            generation,
            ray_queue,
            rays,
            stop,
            stats: Arc::clone(&self.stats),
            loader: handle,
            #[cfg(feature = "fault-probe")]
            retired_loaders: self.config.retired_loaders(),
            remote,
            mailbox,
            resident_tx,
            programs,
            pipelines,
            secondary_views: Vec::with_capacity(secondary_count),
            secondary_count,
            animation: AnimationStats::default(),
            skin_compute_dispatches: std::cell::Cell::new(0),
            main_cull_dispatches: std::cell::Cell::new(0),
            skin_main_draws: std::cell::Cell::new(0),
            skin_secondary_draws: std::cell::Cell::new(0),
            skin_main_shadow_draws: std::cell::Cell::new(0),
            main_shadow_drew: std::cell::Cell::new(false),
            skin_secondary_shadow_draws: std::cell::Cell::new(0),
            pending: None,
            current,
            readback,
            tentative: None,
            material: None,
        }
    }

    fn stage_rebuild(&self, surface: &SceneSurface<'_>) -> PreparedCooked {
        let (indexed_path, mut fallback) = self.config.draw_path.resolve(surface);
        let translucent = self.config.meshes.iter().any(|p| p.transmission > 0.0)
            || self
                .config
                .skinned
                .iter()
                .any(|s| s.geometry.transmission > 0.0);
        let planned_fallback = fallback.is_some();
        let (device, programs) = surface.device.prepare_pipelines(surface.pool);
        let mut staged = surface.clone();
        staged.device = &device;
        let mut target = material::Target::new(
            &staged,
            self.epoch + 1,
            self.config.meshes.iter().any(MeshPlacement::shades_detail),
            translucent,
        );
        let mut pipelines = draw::Pipelines::new(
            &staged,
            &mut target,
            indexed_path,
            &self.config,
            &mut fallback,
        );
        // Later material trials validate independently. A rejected mesh-stage
        // attempt may have produced invalid handles inside a nested error scope.
        target.device.clone_from(surface.device);
        let programs = if !planned_fallback && fallback.is_some() {
            thrum_render::device::PipelineResidency::default()
        } else {
            pipelines.reuse_models(surface.pool);
            programs
        };
        #[cfg(feature = "draw-probe")]
        pipelines.probe(self.draw_probe.clone());
        let stages = pipelines.uses_mesh_stages();
        let rays = RayDemand::of(surface);
        let reuse = self.live.as_ref().filter(|live| {
            live.residency.device() == surface.pool.generation()
                && live.generation == surface.generation
                && live
                    .pipelines
                    .as_ref()
                    .is_some_and(|pipelines| pipelines.uses_mesh_stages() == stages)
                && live.rays.serves(rays)
        });
        let retiring_rays =
            reuse.is_some_and(|live| live.ray_queue.is_some() && !surface.ray_demand);
        let current = reuse
            .and_then(|live| live.current.as_ref())
            .map(|(set, _)| {
                let set = if retiring_rays {
                    share_device(set.without_ray_meshes())
                } else {
                    Arc::clone(set)
                };
                let bound = pipelines.bind(&set, &self.config);
                (set, Solid::new(bound))
            });
        let readback =
            (indexed_path == CookedDrawPath::Indirect).then(|| Readback::new(surface.device));
        let reuse_live = reuse.is_some() && !retiring_rays;
        let loader = (!reuse_live).then(|| self.prepare_loader(surface, &pipelines));
        PreparedCooked {
            pool: surface.pool.clone(),
            target,
            programs,
            pipelines: Solid::new(pipelines),
            readback,
            current,
            loader,
            reuse_live,
            retiring_rays,
            indexed_path,
            fallback,
            recipe: surface.recipe,
            generation: surface.generation,
            secondary_count: surface.secondary_surfaces.len(),
            ray_queue: surface.ray_demand.then(|| surface.queue.clone()),
            rays,
        }
    }

    #[cfg(thrum_flat)]
    fn rebuild_inner(
        &mut self,
        _: &SceneSurface<'_>,
    ) -> Result<(), thrum_render::runtime::FrameError> {
        Err(thrum_render::runtime::FrameError::InvalidState(
            "this program was built for 2D scenes",
        ))
    }

    #[cfg(not(thrum_flat))]
    fn rebuild_inner(
        &mut self,
        surface: &SceneSurface<'_>,
    ) -> Result<(), thrum_render::runtime::FrameError> {
        let internal = surface.device.push_error_scope(wgpu::ErrorFilter::Internal);
        let memory = surface
            .device
            .push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = surface
            .device
            .push_error_scope(wgpu::ErrorFilter::Validation);
        let prepared = self.stage_rebuild(surface);
        // Native wgpu validates synchronously. A backend whose scope is still pending
        // reports any uncaptured error through the device handler, as on first attach.
        let errors = [validation, memory, internal].map(|scope| {
            let mut pop = std::pin::pin!(scope.pop());
            match pop
                .as_mut()
                .poll(&mut std::task::Context::from_waker(std::task::Waker::noop()))
            {
                std::task::Poll::Ready(error) => error,
                std::task::Poll::Pending => None,
            }
        });
        if let Some(error) = errors.into_iter().flatten().next() {
            return Err(thrum_render::runtime::FrameError::gpu(
                "cooked pipelines",
                error,
            ));
        }
        let restart = !prepared.reuse_live;
        self.install_rebuild(prepared);
        if restart
            && let Some(live) = &mut self.live
            && let Some(remote) = &mut live.remote
        {
            remote.prepare_newest(&live.mailbox, &live.stop);
        }
        Ok(())
    }

    fn install_rebuild(&mut self, mut prepared: PreparedCooked) {
        let PreparedCooked {
            reuse_live,
            retiring_rays,
            indexed_path,
            generation,
            secondary_count,
            ..
        } = prepared;
        // A material candidate for the previous surface cannot publish. The new pipelines draw
        // the built-in material until the accepted hook validates against this surface.
        self.epoch += 1;
        if let Some(held) = self.live.as_mut().and_then(|live| live.material.take()) {
            self.material.release(&held);
        }
        self.material.retarget(&prepared.target);
        if let Ok(mut stats) = self.stats.lock() {
            stats.draw_path = Some(if prepared.pipelines.uses_mesh_stages() {
                CookedDrawPath::MeshStages
            } else {
                indexed_path
            });
            stats.requested_draw_path = Some(self.config.draw_path);
            stats.recipe = Some(prepared.recipe);
            stats.draw_fallback = prepared.fallback.take();
            stats.visible_meshlets = None;
            stats.secondary_draw_paths.clear();
        }
        if let Some(live) = self.live.as_mut().filter(|_| reuse_live) {
            // Same device: the scene shader or layouts may have changed; resources stay, history
            // restarts with the new bindings.
            live.readback = prepared.readback;
            live.programs = prepared.programs;
            live.pipelines = Some(prepared.pipelines);
            live.current = prepared.current.map(|(set, bound)| (set, Some(bound)));
            live.secondary_views = Vec::with_capacity(secondary_count);
            live.secondary_count = secondary_count;
            live.tentative = None;
            #[cfg(feature = "draw-probe")]
            live.sun_caster_draws.get_mut().clear();
            if let Some(pending) = live.pending.as_mut() {
                pending.bound = None;
            }
        } else {
            let old = self.live.take();
            if retiring_rays {
                // The new Maps arena uses committed rows. Replan an unsent
                // cooked publication against the raster set that last drew.
                if let Some(pending) = old.as_ref().and_then(|live| live.pending.as_ref()) {
                    if let Some(rows) = &self.config.rows {
                        rows.updates.discard_preparation();
                    }
                    if pending.ready
                        && (self.config.rows.is_some() || !self.config.leased.is_empty())
                    {
                        if let Some((set, _)) = &prepared.current {
                            offer_leases(&self.lease, &self.config.leased, set, generation);
                        } else {
                            self.lease.clear();
                        }
                    }
                }
            } else {
                // An incompatible device or draw stream needs new residency.
                self.lease.clear();
                self.config.retire_models();
                if let Some(rows) = &self.config.rows {
                    rows.updates.invalidate_device();
                }
                if let Ok(mut stats) = self.stats.lock() {
                    (stats.drawn, stats.drawn_manifest_hash) = (None, None);
                    stats.product_serial = None;
                    stats.drawn_placements.clear();
                    stats.resident_detail_bytes = 0;
                    stats.resident_font_bytes = 0;
                    stats.drawn_device_generation = None;
                    stats.last_frame_history = None;
                    stats.mesh_stage_exclusions.clear();
                    stats.mesh_buffer_bytes = 0;
                    stats.mesh_stage_bytes = 0;
                    #[cfg(feature = "draw-probe")]
                    {
                        stats.submitted_ray_builds = 0;
                        stats.ray_mesh_storage.clear();
                        stats.draw_residency = draw_probe::DrawResidency::default();
                        stats.sun_caster_draws.clear();
                    }
                }
            }
            drop(old);
            self.live = Some(self.start(
                prepared.loader.take().expect("staged cooked loader"),
                generation,
                prepared.pool.clone(),
                Some(prepared),
            ));
        }
        #[cfg(feature = "draw-probe")]
        if let Some(live) = &self.live
            && let Some((set, Some(bound))) = &live.current
            && let Ok(mut stats) = self.stats.lock()
        {
            stats.draw_residency = live.draw_pipelines().draw_residency(
                bound,
                set,
                live.readback.as_ref().map(|readback| &readback.buffer),
            );
            if retiring_rays {
                set.report_mesh_storage(&self.config.held(&set.demand.models).0, &mut stats);
            }
        }
    }

    fn live_for(&mut self, frame: &ContributionFrame) -> Option<&mut Live> {
        self.live
            .as_mut()
            .filter(|live| live.generation == frame.generation)
    }
}

fn font_stamp(set: &load::resident::ResidentSet) -> Option<thrum_render::sprite::PaintStamp> {
    (set.demand.font_scale != 0).then_some(thrum_render::sprite::PaintStamp {
        head: set.head,
        scale: set.demand.font_scale,
    })
}

fn font_candidate(
    requests: &[LeaseRequest],
    set: &load::resident::ResidentSet,
) -> Option<FontCandidate> {
    Some(FontCandidate {
        stamp: font_stamp(set)?,
        sheets: requests
            .iter()
            .zip(&set.leased)
            .filter_map(|(request, (_, _, _, texture))| {
                if texture.font.is_some() {
                    return None;
                }
                Some((request.name.clone(), texture.sheet.clone()?))
            })
            .collect(),
        fonts: requests
            .iter()
            .zip(&set.leased)
            .filter_map(|(request, (_, _, _, texture))| {
                Some((request.name.clone(), texture.font.clone()?))
            })
            .collect(),
    })
}

fn offer_leases(
    lease: &ProductLease,
    requests: &[LeaseRequest],
    set: &load::resident::ResidentSet,
    device_generation: u64,
) {
    let products = set
        .leased
        .iter()
        .zip(requests)
        .map(
            |((hash, portable_hash, profile, texture), request)| LentProduct {
                name: request.name.clone(),
                hash: *hash,
                portable_hash: *portable_hash,
                profile: *profile,
                device_generation,
                serial: 0, // Assigned by the lease's lifetime counter at offer.
                view: texture.view.clone(),
                texture: texture.texture.clone(),
                sheet: texture.sheet.clone(),
            },
        )
        .collect();
    lease.offer(set.generation, products, font_stamp(set));
}

impl CookedAssets {
    fn draw_sun_casters(
        &self,
        cascade: Option<&SecondaryShadowCascade>,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        if let Some(live) = &self.live {
            live.main_shadow_drew.set(false);
        }
        if let Some(live) = &self.live
            && let Some(bound) = live.drawn()
        {
            let skin_draws = live.draw_pipelines().skin.as_ref().map_or(0, |skin| {
                skin.draw_shadow(&bound.skins, pass, None, cascade)
            });
            let copies = bound
                .instances
                .as_ref()
                .map_or(0, |copies| copies.draw_shadow(None, cascade, pass));
            live.skin_main_shadow_draws
                .set(live.skin_main_shadow_draws.get() + skin_draws);
            let draws =
                live.draw_pipelines().draw_shadow(bound, pass, cascade) + skin_draws + copies;
            live.main_shadow_drew.set(draws > 0);
            #[cfg(not(feature = "draw-probe"))]
            let _ = draws;
            #[cfg(feature = "draw-probe")]
            live.sun_caster_draws.borrow_mut().push(draws);
        }
    }
}

/// LOD selection, cull buffers, poses and visibility for one camera.
/// Immutable geometry, textures, materials and loading stay with the
/// resident product. A publication retires every camera's previous LOD.
#[derive(Default)]
pub struct CookedView {
    product: std::sync::Weak<load::resident::ResidentSet>,
    bound: Option<Solid<draw::Bound>>,
    secondary: Vec<thrum_render::contribution::SecondaryViewFrame>,
}

#[cfg(test)]
mod draw_path_tests {
    use super::CookedDrawPath;

    #[test]
    fn separate_material_sets_survive_replacement_of_the_named_models() {
        use super::{CookedAssets, CookedConfig};
        use std::{path::PathBuf, sync::Arc};
        use thrum_render::contribution::{FeatureSlot, FeatureTable};

        let config = || CookedConfig::new(PathBuf::from("unused"), Vec::new());
        let main = CookedAssets::new(config()).unwrap();
        let original = Arc::downgrade(&main.stats());
        let mut table = FeatureTable::new(vec![Box::new(main)]);
        let others = [(), ()].map(|()| {
            let assets = CookedAssets::additional(config()).unwrap();
            let held = Arc::downgrade(&assets.stats());
            table.push(Box::new(assets));
            held
        });
        assert!(original.upgrade().is_some());
        assert_eq!(table.position(FeatureSlot::Models), Some(0));
        table.push(Box::new(CookedAssets::new(config()).unwrap()));
        assert!(original.upgrade().is_none());
        assert!(others.iter().all(|held| held.upgrade().is_some()));
        drop(table);
        assert!(others.iter().all(|held| held.upgrade().is_none()));
    }

    #[test]
    fn only_known_indirect_support_selects_indirect() {
        assert_eq!(CookedDrawPath::select(None), CookedDrawPath::Direct);
        assert_eq!(
            CookedDrawPath::select(Some(wgpu::DownlevelFlags::empty())),
            CookedDrawPath::Direct
        );
        assert_eq!(
            CookedDrawPath::select(Some(wgpu::DownlevelFlags::INDIRECT_EXECUTION)),
            CookedDrawPath::Indirect
        );
    }
}
