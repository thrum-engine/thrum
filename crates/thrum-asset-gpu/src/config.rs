//! What a cooked scene requests and the subset that changes while it runs.

use std::sync::Arc;
#[cfg(feature = "draw-probe")]
use std::sync::Mutex;
#[cfg(feature = "fault-probe")]
use std::sync::mpsc::{Receiver, Sender, channel};
#[cfg(feature = "fault-probe")]
use std::thread::JoinHandle;
use std::time::Duration;

use thrum_asset::Profile;

#[cfg(feature = "fault-probe")]
use crate::FaultProbe;
#[cfg(feature = "draw-probe")]
use crate::draw_probe;
use crate::load::resident::Demand;
use crate::{
    CookedDrawPath, CookedSource, CrownImpostorBatch, FOLIAGE_REFERENCE_HEIGHT_PX,
    FoliageColourError, FoliageWind, FontScale, LeaseRequest, MeshLod, MeshPlacement,
    ModelInstances, SkinnedPlacement, SkinningRequest, VolumePlacement, foliage, ground, rows,
};

/// Whether foliage frustum and caster culling runs, or is bypassed for boundary witnesses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum FoliageCulling {
    /// Cull foliage against each view and caster volume (the default).
    #[default]
    Enabled,
    /// Diagnostic: draw every foliage instance in every view.
    Bypassed,
}

/// Whether rigid placements outside the main view skip their main-view work.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RigidCulling {
    /// Skip main-view draws and meshlet culls for placements outside the view (the default).
    #[default]
    Enabled,
    /// Diagnostic control: submit every selected rigid placement to the main view.
    Bypassed,
}

#[derive(Clone, Copy, Debug)]
enum FoliageCoverageReplay {
    Disabled,
    Enabled,
}

/// What to load and how fast to upload it. [`CookedConfig::new`] fills in the defaults.
#[derive(Clone, Debug)]
pub struct CookedConfig {
    cache: Arc<thrum_animation::AssetCache>,
    /// Optional per-run observer for remote product loads.
    pub notes: thrum_core::noted::Notes,
    /// Forward path requested for the main view.
    pub draw_path: CookedDrawPath,
    /// Diagnostic switch to draw every meshlet through the mesh stages.
    pub mesh_stage_cull: bool,
    /// Force validation failure during mesh pipeline preparation in a diagnostic build.
    #[cfg(feature = "draw-probe")]
    pub fail_mesh_pipeline: bool,
    /// Optional diagnostic counter buffer written by the object stage.
    #[cfg(feature = "draw-probe")]
    pub mesh_stage_rejections: Option<Arc<Mutex<Option<wgpu::Buffer>>>>,
    /// Optional aggregate object-stage counters for the Sun's maps.
    #[cfg(feature = "draw-probe")]
    pub mesh_stage_shadow_rejections: Option<Arc<Mutex<Option<wgpu::Buffer>>>>,
    /// Negative control for mesh-stage Sun caster parity.
    #[cfg(feature = "draw-probe")]
    pub mesh_stage_shadow_fault: Option<draw_probe::ShadowFault>,
    /// Entity mesh rows participating in the same publication as every other reader.
    pub rows: Option<rows::CookedRows>,
    /// Opt-in one-shot staging fill fault, absent from ordinary builds.
    #[cfg(feature = "fault-probe")]
    pub fault: Option<FaultProbe>,
    #[cfg(feature = "fault-probe")]
    retired_loaders: Option<Sender<JoinHandle<()>>>,
    /// Additional sampled products, resident under the same publication and upload budget.
    pub leased: Vec<LeaseRequest>,
    foliage_coverage: FoliageCoverageReplay,
    foliage_detail_scale: f32,
    foliage_colours: foliage::PlantColours,
    /// Shared committed wind source for all foliage geometry and impostor batches.
    pub foliage_wind: Option<FoliageWind>,
    /// Diagnostic switch that bypasses foliage frustum and caster culling for boundary witnesses.
    pub foliage_culling: FoliageCulling,
    /// Diagnostic switch that submits off-camera rigid placements to the main view, as an
    /// unculled control for the same framing.
    pub rigid_culling: RigidCulling,
    /// Far-crown octahedral impostor batches, sharing leased colour/data atlases across views.
    pub crown_impostors: Vec<CrownImpostorBatch>,
    sheet_leases: std::collections::BTreeSet<String>,
    font_leases: std::collections::BTreeSet<String>,
    font_scale: FontScale,
    /// Where the cooked products come from: a store folder written by `thrum-cook` (a
    /// `PathBuf` converts), or a fetched remote feed.
    pub source: CookedSource,
    /// Immutable publication admitted by the caller, rather than following store edits.
    pub pinned: Option<thrum_asset::Head>,
    /// Meshes to draw, each with its texture, transform and material.
    pub meshes: Vec<MeshPlacement>,
    /// Optional surfaces of one or more seam-compatible levels, on the `Auto`, `Indirect` or
    /// `Direct` path. Only the finest level casts Sun shadows and draws in secondary views.
    pub mesh_lods: Vec<MeshLod>,
    /// Ground page identity, neighbours and stitches of each entry of `mesh_lods`, in the same
    /// order. Empty: each surface is page `index` with no neighbours or stitches.
    pub ground_layout: Vec<ground::GroundLayout>,
    /// Portable drawn skins sharing this resident publication.
    pub skinned: Vec<SkinnedPlacement>,
    /// Models that a list places afresh for every frame. Its models load with this publication.
    pub instances: Option<ModelInstances>,
    /// Skinning path requested for near and mid skinned placements.
    pub skinning: SkinningRequest,
    /// Measure main-view skin drawing at a render pass boundary on a diagnostic run.
    pub isolate_skin_draw: bool,
    /// A density volume to draw, if any. Default: none.
    pub volume: Option<VolumePlacement>,
    /// Bytes of staged copies recorded per frame, which spreads a large publication over
    /// several frames (at least one copy unit always progresses). Default:
    /// [`DEFAULT_UPLOAD_BUDGET`].
    pub upload_budget: u64,
    /// How often the loader thread checks the store's `HEAD` for a newly cooked generation.
    /// Default: 20 ms.
    pub poll_interval: Duration,
    /// Texture profiles to prefer, best first; formats the device cannot sample are skipped,
    /// repeats are dropped and Portable stays last. Default: `None`, the device's best.
    /// A download client takes the same order from [`profile_choice`](crate::profile_choice).
    pub texture_preference: Option<Vec<Profile>>,
}

/// Default [`CookedConfig::upload_budget`]: 8 MiB of copies per frame, a small fraction of a
/// frame on current GPUs.
pub const DEFAULT_UPLOAD_BUDGET: u64 = 8 << 20;

impl CookedConfig {
    /// Share a host's device-independent CPU publications through scene and device replacements.
    pub fn use_cache(&mut self, cache: Arc<thrum_animation::AssetCache>) {
        self.cache = cache;
    }

    /// Draw `meshes` from `source`, with no volume and the default upload budget, poll
    /// interval and texture profiles.
    pub fn new(source: impl Into<CookedSource>, meshes: Vec<MeshPlacement>) -> Self {
        Self {
            draw_path: CookedDrawPath::Auto,
            mesh_stage_cull: true,
            #[cfg(feature = "draw-probe")]
            fail_mesh_pipeline: false,
            #[cfg(feature = "draw-probe")]
            mesh_stage_rejections: None,
            #[cfg(feature = "draw-probe")]
            mesh_stage_shadow_rejections: None,
            #[cfg(feature = "draw-probe")]
            mesh_stage_shadow_fault: None,
            rows: None,
            #[cfg(feature = "fault-probe")]
            fault: None,
            #[cfg(feature = "fault-probe")]
            retired_loaders: None,
            leased: Vec::new(),
            foliage_coverage: FoliageCoverageReplay::Disabled,
            foliage_detail_scale: 1.0,
            foliage_colours: foliage::PlantColours::default(),
            foliage_wind: None,
            foliage_culling: FoliageCulling::Enabled,
            rigid_culling: RigidCulling::Enabled,
            crown_impostors: Vec::new(),
            sheet_leases: std::collections::BTreeSet::new(),
            font_leases: std::collections::BTreeSet::new(),
            font_scale: FontScale::default(),
            cache: Arc::default(),
            notes: thrum_core::noted::Notes::default(),
            source: source.into(),
            pinned: None,
            meshes,
            mesh_lods: Vec::new(),
            ground_layout: Vec::new(),
            skinned: Vec::new(),
            instances: None,
            skinning: SkinningRequest::Auto,
            isolate_skin_draw: false,
            volume: None,
            upload_budget: DEFAULT_UPLOAD_BUDGET,
            poll_interval: Duration::from_millis(20),
            texture_preference: None,
        }
    }

    /// Enable one diagnostic replay to count projected candidates and cutout coverage.
    /// Keep disabled when measuring steady rendering cost.
    pub fn observe_foliage_coverage(&mut self) {
        self.foliage_coverage = FoliageCoverageReplay::Enabled;
    }

    /// Scale every foliage detail range: a plant is measured against a reference view
    /// [`FOLIAGE_REFERENCE_HEIGHT_PX`] × `scale` pixels high, so 2 keeps each detail tier out
    /// to twice the distance and 0.5 to half. The default is 1. Render scale and display
    /// density never move a plant's boundaries; this explicit setting, and the
    /// `foliage-detail-percent` quality knob that changes it at runtime, do. A scale that is not
    /// finite and positive is refused when the cooked contribution is created.
    pub fn set_foliage_detail_scale(&mut self, scale: f32) {
        self.foliage_detail_scale = scale;
    }

    /// The foliage detail scale (see [`Self::set_foliage_detail_scale`]).
    #[must_use]
    pub fn foliage_detail_scale(&self) -> f32 {
        self.foliage_detail_scale
    }

    /// Give plantings their own colours: a linear RGB factor within 0–1 for each planting ID,
    /// multiplied once into the base colour of every representation of that plant, in every view.
    /// Plants keep sharing their batch, and an ID with no colour keeps its material's.
    ///
    /// Channels round to eight bits. The factor multiplies whatever a [`MaterialHook`](crate::MaterialHook) returns for
    /// a mesh, and a crown impostor's colour, which no hook sees. It leaves alpha, emission,
    /// roughness, wind and shadows alone. Colours follow the ID, not the order or batch of the
    /// plants, so a new configuration can recolour a stand without disturbing its wind.
    ///
    /// Calls add up, so each cell of a stand can assign its own plants. An ID that no batch plants
    /// has no effect.
    ///
    /// # Errors
    /// Refuses an ID that already has a colour and channels that are not finite within 0–1, naming
    /// the planting. A refused call assigns nothing.
    ///
    /// # Examples
    ///
    /// A shaded grove, darker toward its middle, and a mixed-age stand:
    ///
    /// ```
    /// use thrum_asset_gpu::{CookedConfig, FoliageBatch, FoliageColourError, FoliageInstance, MeshPlacement};
    ///
    /// fn plant(id: u64, x: f32, scale: f32) -> FoliageInstance {
    ///     FoliageInstance { id, root: [x, 0.0, 0.0], scale, yaw_degrees: 0.0 }
    /// }
    ///
    /// # fn main() -> Result<(), FoliageColourError> {
    /// let ferns: Vec<_> = (0..8).map(|i| plant(i, i as f32 - 3.5, 1.0)).collect();
    /// let trees = [plant(100, -6.0, 0.7), plant(101, 6.0, 1.2)];
    /// let batch = |instances: &[FoliageInstance]| FoliageBatch {
    ///     wind_mask: "textures/wind".into(),
    ///     wind: [0.0, 0.0],
    ///     cutout: true,
    ///     instances: instances.to_vec(),
    /// };
    /// let mut config = CookedConfig::new(
    ///     std::path::PathBuf::from("cooked"),
    ///     vec![
    ///         MeshPlacement::new("meshes/fern", "textures/fern").foliage(batch(&ferns)),
    ///         MeshPlacement::new("meshes/fir", "textures/fir").foliage(batch(&trees)),
    ///     ],
    /// );
    /// config.set_foliage_colours(ferns.iter().map(|fern| {
    ///     let light = (fern.root[0].abs() / 4.0).min(1.0);
    ///     (fern.id, [0.5 + 0.5 * light, 0.65 + 0.35 * light, 0.5 + 0.3 * light])
    /// }))?;
    /// config.set_foliage_colours(trees.iter().map(|tree| {
    ///     let young = tree.scale < 1.0;
    ///     (tree.id, if young { [1.0, 0.98, 0.6] } else { [0.55, 0.7, 0.65] })
    /// }))?;
    /// # Ok(())
    /// # }
    /// ```
    pub fn set_foliage_colours(
        &mut self,
        colours: impl IntoIterator<Item = (u64, [f32; 3])>,
    ) -> Result<(), FoliageColourError> {
        self.foliage_colours.assign(colours)
    }

    /// Vertical pixels of the reference view foliage detail is measured against.
    pub(crate) fn foliage_reference_height_px(&self) -> f32 {
        FOLIAGE_REFERENCE_HEIGHT_PX * self.foliage_detail_scale
    }

    pub(crate) fn replays_foliage_coverage(&self) -> bool {
        matches!(self.foliage_coverage, FoliageCoverageReplay::Enabled)
    }

    /// Request the page array and frame table of one cooked sprite sheet.
    pub fn lease_sheet(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.sheet_leases.insert(name.clone()) {
            self.leased.push(LeaseRequest {
                name,
                dimension: wgpu::TextureDimension::D2,
            });
        }
    }

    /// Lease the named font's pixel sheet at the interface's requested scale.
    pub fn lease_font(&mut self, name: impl Into<String>) {
        let name = name.into();
        if self.font_leases.insert(name.clone()) {
            self.leased.push(LeaseRequest {
                name,
                dimension: wgpu::TextureDimension::D2,
            });
        }
    }

    /// Shared scale request for this scene's font reader.
    pub fn font_scale_request(&self) -> FontScale {
        self.font_scale.clone()
    }

    pub(crate) fn font_scale(&self) -> u32 {
        if self.font_leases.is_empty() {
            0
        } else {
            self.font_scale.get()
        }
    }

    /// What the scene asks for now.
    pub(crate) fn cache(&self) -> &thrum_animation::AssetCache {
        &self.cache
    }

    pub(crate) fn foliage_colours(&self) -> &foliage::PlantColours {
        &self.foliage_colours
    }

    pub(crate) fn has_fonts(&self) -> bool {
        !self.font_leases.is_empty()
    }

    pub(crate) fn has_sheets(&self) -> bool {
        !self.sheet_leases.is_empty()
    }

    pub(crate) fn leases_font(&self, name: &str) -> bool {
        self.font_leases.contains(name)
    }

    pub(crate) fn leases_sheet(&self, name: &str) -> bool {
        self.sheet_leases.contains(name)
    }

    #[cfg(feature = "fault-probe")]
    pub(crate) fn retired_loaders(&self) -> Option<Sender<JoinHandle<()>>> {
        self.retired_loaders.clone()
    }

    pub(crate) fn demand(&self) -> Demand {
        Demand {
            font_scale: self.font_scale(),
            models: self
                .instances
                .as_ref()
                .map_or_else(Default::default, ModelInstances::kept),
        }
    }

    pub(crate) fn retire_models(&self) {
        if let Some(list) = &self.instances {
            list.retire();
        }
    }

    /// The placements a set for these models of [`Self::instances`] holds, in its order: every
    /// fixed one, then those of the models.
    pub(crate) fn held(&self, models: &[usize]) -> (Vec<&MeshPlacement>, Vec<&SkinnedPlacement>) {
        let Some(list) = &self.instances else {
            return (self.meshes.iter().collect(), self.skinned.iter().collect());
        };
        let (meshes, still) = self
            .meshes
            .split_at(self.meshes.len() - list.models().len());
        let (skinned, moving) = self
            .skinned
            .split_at(self.skinned.len() - list.moving().count());
        let moving = list
            .moving()
            .zip(moving)
            .filter(|((model, _), _)| models.contains(model))
            .map(|(_, skin)| skin);
        (
            meshes
                .iter()
                .chain(models.iter().map(|model| &still[*model]))
                .collect(),
            skinned.iter().chain(moving).collect(),
        )
    }
}

#[cfg(feature = "fault-probe")]
/// Joins retired store loaders at the end of a test, without waiting on the render thread.
/// Declare this after the scratch folder and before any hosts that read the folder.
pub struct LoaderDrain {
    retired: Receiver<JoinHandle<()>>,
    send: Sender<JoinHandle<()>>,
}

#[cfg(feature = "fault-probe")]
impl Default for LoaderDrain {
    fn default() -> Self {
        let (send, retired) = channel();
        Self { retired, send }
    }
}

#[cfg(feature = "fault-probe")]
impl LoaderDrain {
    /// Collect every loader this configuration starts, including after device replacement.
    pub fn track(&self, config: &mut CookedConfig) {
        config.retired_loaders = Some(self.send.clone());
    }
}

#[cfg(feature = "fault-probe")]
impl Drop for LoaderDrain {
    fn drop(&mut self) {
        // The hosts have already retired and handed off their loaders. Don't wait for config
        // clones to disconnect, and don't mask a test panic with a panic from a retired loader.
        for loader in self.retired.try_iter() {
            drop(loader.join());
        }
    }
}
