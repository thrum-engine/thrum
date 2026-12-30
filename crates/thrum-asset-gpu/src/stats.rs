//! Observations tied to staged and submitted publications.

use std::sync::{Arc, Mutex};
#[cfg(not(target_arch = "wasm32"))]
use std::time::Instant;
use thrum_asset::{ContentHash, Profile};
#[cfg(target_arch = "wasm32")]
use web_time::Instant;

#[cfg(feature = "draw-probe")]
use crate::draw_probe;
use crate::{AnimationStats, CookedDrawPath, FoliageCoverage, FoliageDraws, MeshLodSample, ground};

/// What the last submitted frame drew from a list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct InstanceStats {
    /// Copies in the list whose model is resident.
    pub shown: usize,
    /// Copies the main camera could see.
    pub in_view: usize,
    /// Draw calls of the main camera's shaded pass.
    pub main_draws: usize,
    /// Draw calls of every pass.
    pub draws: usize,
    /// Distinct poses sampled.
    pub poses: usize,
}

/// One publication that became visible.
#[derive(Clone, Debug)]
pub struct SwapRecord {
    /// Every resident mesh, texture, volume and lease originated in a file mapping.
    /// Reused products retain the provenance observed when they were first staged.
    pub mapped: bool,
    /// Published generation.
    pub generation: u64,
    /// When the loader saw its `HEAD`.
    pub head_seen: Instant,
    /// When the loader posted it; its staging fills in bounded chunks from then on.
    pub staged: Instant,
    /// When the render thread recorded its first copy.
    pub first_copy: Instant,
    /// When the render thread recorded its last copy and swapped it in.
    pub swapped: Instant,
    /// Bytes copied from staging (row padding included).
    pub uploaded_bytes: u64,
    /// Frames its copies spanned.
    pub upload_frames: u32,
    /// Texture profile drawn.
    pub texture_profile: Option<Profile>,
    /// Volume profile drawn.
    pub volume_profile: Option<Profile>,
    /// Resident format of each placement's base colour, rigid then skinned, in placement order.
    pub base_colour_formats: Vec<wgpu::TextureFormat>,
    /// Each entity row's base colour product and resident format, in row order.
    pub row_base_colours: Vec<Option<(ContentHash, wgpu::TextureFormat)>>,
}

/// Products bound for a placement in a submitted cooked publication.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PlacementProducts {
    /// Content address of the cooked geometry.
    pub mesh: ContentHash,
    /// Content address of the base-colour texture. A [`MeshPlacement::model`](crate::MeshPlacement::model) wears the materials
    /// inside its mesh product, so this repeats [`Self::mesh`].
    pub base_colour: ContentHash,
    /// Content address and resolved profile of the detail normal. None uses the default slot.
    pub detail_normal: Option<(ContentHash, Profile)>,
    /// Content address and resolved profile of the occlusion texture. None uses the default slot.
    pub occlusion_texture: Option<(ContentHash, Profile)>,
}

impl PlacementProducts {
    /// The products of a model that wears its own materials.
    pub(crate) fn of_model(mesh: ContentHash) -> Self {
        Self {
            mesh,
            base_colour: mesh,
            detail_normal: None,
            occlusion_texture: None,
        }
    }
}

/// Shared observations, readable while the contribution belongs to the frame host.
#[derive(Debug, Default)]
pub struct CookedStats {
    /// Animation work recorded by the latest submitted frame.
    pub animation: AnimationStats,
    /// What the latest submitted frame drew from [`CookedConfig::instances`](crate::CookedConfig::instances).
    pub instances: Option<InstanceStats>,
    /// Number of individual cooked mesh structures encoded in submitted frames on this surface.
    #[cfg(feature = "draw-probe")]
    pub submitted_ray_builds: usize,
    /// Distinct drawn meshes and their position, attribute and index usage, and BLAS presence.
    #[cfg(feature = "draw-probe")]
    pub ray_mesh_storage: Vec<(String, [wgpu::BufferUsages; 3], bool)>,
    /// Actual bound draw commands observed at the last resident swap in a probe build.
    #[cfg(feature = "draw-probe")]
    pub probe_commands: Vec<String>,
    /// Actual INDIRECT-usage buffer count and presence of cull/count/readback resources.
    #[cfg(feature = "draw-probe")]
    pub probe_resources: (usize, bool),
    /// Swaps in order.
    pub swaps: Vec<SwapRecord>,
    /// The newest loader failures, at most 64 (the previous set stays drawn).
    pub errors: Vec<String>,
    /// Typed form of the newest failure that found no product for a logical name in any
    /// profile tried; its text is also in [`Self::errors`].
    pub unavailable: Option<thrum_asset::Unavailable>,
    /// The profile choice of the live device generation's loader, set when it starts.
    pub profile_choice: Option<thrum_asset::ProfileChoice>,
    /// Device generation of each fetched generation refused because it was chosen for another
    /// device generation or another choice (`None`: fetched with no choice). None published.
    pub refused_choices: Vec<Option<u64>>,
    /// Loader failures recorded since the contribution started, including any no longer in
    /// [`Self::errors`]; a reader that remembers it can tell which entries are new.
    pub failures: u64,
    /// [`Self::failures`] when the first set swapped in: later ones were refused while a set drew.
    pub failures_before_first_draw: u64,
    /// Largest staged-copy bytes recorded in one frame.
    pub max_frame_copy_bytes: u64,
    /// How much of the publication on its way has been copied, 0 to 1.
    pub arriving: Option<f32>,
    /// Staged-copy bytes recorded in the most recent frame.
    pub last_frame_copy_bytes: u64,
    /// Staging bytes the current device generation holds (its chunks, filled or not).
    pub staging_bytes: u64,
    /// Most staging bytes held at once, never more than [`STAGING_CHUNKS`](crate::STAGING_CHUNKS) chunks of
    /// [`CookedConfig::upload_budget`](crate::CookedConfig::upload_budget) (at least [`COPY_UNIT`](crate::COPY_UNIT)).
    pub staging_peak_bytes: u64,
    /// CPU draw-range tables retained by the staged level set until uploads finish.
    pub staged_mesh_table_bytes: u64,
    /// Generation currently drawn.
    pub drawn: Option<u64>,
    /// Manifest hash from the same publication as [`Self::drawn`], committed on submission.
    pub drawn_manifest_hash: Option<ContentHash>,
    /// Changes on each submitted publication, including same-sized replacements.
    pub product_serial: Option<thrum_render::device::ProductSerial>,
    /// Submitted products in placement order (rigid, then skinned), committed with the manifest.
    pub drawn_placements: Vec<PlacementProducts>,
    /// Logical mip bytes of distinct detail images in the submitted placement set.
    /// This is a subtotal, not additional to the draw's sampled texture bytes.
    pub resident_detail_bytes: u64,
    /// Bytes of the committed font sheet textures, including their mips.
    pub resident_font_bytes: u64,
    /// Device generation on which the drawn content was submitted.
    pub drawn_device_generation: Option<u64>,
    /// Path selected at the latest rebuild.
    pub draw_path: Option<CookedDrawPath>,
    /// The forward path requested for the main view.
    pub requested_draw_path: Option<CookedDrawPath>,
    /// Recipe used to prepare the current contribution.
    pub recipe: Option<thrum_render::capabilities::Recipe>,
    /// Why an explicit forward path could not be selected.
    pub draw_fallback: Option<String>,
    /// Mesh-stage draws in the latest submitted frame.
    pub mesh_stage_draws: usize,
    /// Indexed indirect draws in the latest submitted main forward pass.
    pub indexed_indirect_draws: usize,
    /// Indexed direct draws in the latest submitted main forward pass.
    pub indexed_direct_draws: usize,
    /// Latest foliage batch counts from a submitted frame, if this scene contains plants.
    pub foliage_draws: Option<FoliageDraws>,
    /// Optional raster witness from the current prepared foliage pipeline.
    pub foliage_coverage: Option<FoliageCoverage>,
    /// Whether the submitted frame dispatched the cooked compute cull.
    pub meshlet_compute_cull: bool,
    /// Placed mesh products excluded by device limits, with the limit that excluded them.
    pub mesh_stage_exclusions: Vec<(String, &'static str)>,
    /// Buffer residency of distinct drawn mesh products, including any meshlet storage.
    pub mesh_buffer_bytes: u64,
    /// Bytes of additional meshlet storage in distinct drawn mesh products.
    pub mesh_stage_bytes: u64,
    /// Logical bytes of the cooked draw resources in the submitted resident set.
    #[cfg(feature = "draw-probe")]
    pub draw_residency: draw_probe::DrawResidency,
    /// Cooked draws issued by the main Sun caster contribution in the latest submission.
    #[cfg(feature = "draw-probe")]
    pub sun_caster_draws: Vec<usize>,
    /// Resident position and attribute buffers with storage usage.
    pub mesh_stage_vertex_streams: usize,
    /// Candidate recorded by the latest encoding, including an encoding that was discarded.
    #[cfg(feature = "draw-probe")]
    pub recorded_material: Option<u64>,
    /// Bits of the `cooked_simulation_seconds()` value the latest submitted frame's material
    /// hooks read.
    #[cfg(feature = "draw-probe")]
    pub submitted_clock_bits: u32,
    /// Slot index and resolved cooked draw path for each view with meshes in the
    /// most recent submitted frame. A slot can use Direct while the main uses Indirect.
    pub secondary_draw_paths: Vec<(usize, CookedDrawPath)>,
    /// Meshlets the GPU cull kept and the meshlets placed, from a recent frame. None on the direct path.
    pub visible_meshlets: Option<(u32, u32)>,
    /// Newest generation the loader has staged (drawn or still uploading).
    pub staged: Option<u64>,
    /// Latest fully queued mapped-store upload, as (queued generation, drawn base generation).
    #[cfg(feature = "staging-probe")]
    pub filled_staging: Option<(u64, Option<u64>)>,
    /// Frames this contribution recorded into, submitted or not.
    pub recorded_frames: u64,
    /// Publication whose last copy this frame recorded, before submission or discard.
    pub recorded_last_copy: Option<u64>,
    /// Recorded frames whose encoder was submitted.
    pub submitted_frames: u64,
    /// Whether the most recent submitted frame drew its meshes with valid motion history
    /// (`false` on a new set's first frame, after a rebuild or a view history reset).
    pub last_frame_history: Option<bool>,
    /// Primary draw selections from the last successful submission.
    pub mesh_lods: Vec<MeshLodSample>,
    /// The ground selection the last successful submission drew, which ground readers pin.
    /// A discarded frame leaves it unchanged.
    pub ground_selection: Option<Arc<ground::GroundSelection>>,
    /// Rigid placements and selected surface levels the latest submitted frame drew in the main
    /// view. Placements outside the view still cast Sun shadows and draw in secondary views.
    pub submitted_rigid_meshes: usize,
    /// Rigid placements and selected surface levels the latest submitted frame left out of the
    /// main view because their placed bounds miss it.
    pub culled_rigid_meshes: usize,
    /// Triangles of [`Self::submitted_rigid_meshes`], before any meshlet culling.
    pub submitted_rigid_triangles: u64,
    /// Meshlet cull dispatches the latest submitted frame recorded for the main view. Secondary
    /// view culls are not included.
    pub main_meshlet_cull_dispatches: usize,
    /// Bytes of level-specific instance history records written for the last submitted frame.
    pub mesh_lod_history_upload_bytes: u64,
    /// Logical material, instance and texture bytes in the preloaded direct-level set.
    pub mesh_lod_material_bytes: u64,
}

/// Record the ground selection a submission accepted for ground readers.
pub(crate) fn publish_ground(
    stats: &Mutex<CookedStats>,
    accepted: Option<Arc<ground::GroundSelection>>,
) {
    if let Ok(mut stats) = stats.lock() {
        stats.ground_selection = accepted;
    }
}
