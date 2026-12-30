//! Values published for the accepted water picture.
use crate::{CausticProjection, ForcingWitness, RainImpactReport, foam, interaction, quality};

/// A submitted secondary view of scenery reflected about a water level.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MirrorViewDraw {
    /// Reflecting plane height in world metres.
    pub level: f32,
    /// Pixel dimensions of the secondary viewport.
    pub extent: [u32; 2],
}

/// Last accepted water picture for a local player. The previous eye is
/// the one whose surface and mirror histories are resident in this view.
#[derive(Clone, Copy, Debug)]
pub struct WaterCameraReport {
    /// Camera in world coordinates.
    pub eye: [f32; 3],
    /// Camera of the last submitted picture on this screen.
    pub previous_eye: Option<[f32; 3]>,
    /// Mirror levels selected from this player's frustum.
    pub mirrors: [Option<MirrorViewDraw>; 2],
    /// Whether this camera reuses its preceding lens coverage.
    pub lens_history_valid: Option<bool>,
}

/// Preparation facts read by diagnostics without retaining GPU resources.
#[derive(Clone, Debug, Default)]
pub struct WaterReport {
    /// Per-player pictures, indexed by local seat.
    pub players: [Option<WaterCameraReport>; 4],
    /// The quality selection asked for and the one that runs, at the last preparation.
    pub quality: Option<quality::Resolved>,
    /// Allocated ray projection after checking device limits. Absent when caustics are off.
    pub caustic_projection: Option<CausticProjection>,
    /// Resolved water and wave kernel path. No value before successful preparation.
    pub kernel_path: Option<&'static str>,
    /// Prepared vertices, including the horizon skirt.
    pub vertices: u32,
    /// Prepared vertices by water body, in declaration order.
    pub bodies: Vec<(String, u32)>,
    /// Hollow vertices referenced by the surface submission, including shore margins.
    pub hollow_surface_vertices: u32,
    /// Actual allocation sizes, keyed by resource name.
    pub resources: Vec<(String, u64)>,
    /// Fragment-stage sampled textures used by the prepared rain water surface.
    pub surface_sampled_textures: Option<usize>,
    #[cfg(all(test, not(target_arch = "wasm32")))]
    pub(super) river_operations: Option<u64>,
    /// Whether the surface's direct Sun reads the scene's Ground band at the water. `None`
    /// when the scene has no Ground band; `Some(false)` when the surface's own bindings with
    /// the band's exceed a per-stage limit of the device, so the band's fog above the water
    /// does not dim its Sun.
    pub surface_reads_ground_band: Option<bool>,
    /// Last submitted interaction counters, when enabled.
    pub interaction: Option<interaction::Report>,
    /// Whether the last submitted lens admitted underwater composition, when enabled.
    pub underwater_admitted: Option<bool>,
    /// Whether the last submitted lens had an accepted predecessor at
    /// the current capacity, independent of dry or wet admission.
    pub lens_history_valid: Option<bool>,
    /// Last submitted foam counters, when enabled.
    pub foam: Option<foam::Report>,
    /// Serial of the pattern last used by a history-advancing submission.
    pub foam_pattern: Option<u64>,
    /// Number of submitted changes to the bound foam pattern.
    pub foam_pattern_invalidations: u64,
    /// Live drops in the two submitted rain bands, when prepared.
    pub rain_drops: Option<[usize; 2]>,
    /// Coupled near-field events when a physical rain domain is attached.
    pub rain_impacts: Option<RainImpactReport>,
    /// Whether the most recently submitted view evaluated the flow bands.
    pub flow_bands_ran: Option<bool>,
    /// Seconds since the flow evaluation used on the submitted surface.
    pub submitted_flow_age: Option<f64>,
    /// Display time, in water seconds, at the most recently accepted submission.
    pub water_seconds: Option<f64>,
    /// Display time at the preceding accepted submission, including a held view.
    pub prior_water_seconds: Option<f64>,
    /// Depth policy on the most recent view with a prepared river field.
    pub river_depth: Option<quality::RiverDepth>,
    /// Tick submissions that evaluated the flow field for posted query points.
    pub flow_query_evaluations: u64,
    /// Ambient bands evaluated by the last history-advancing view, coarse to fine.
    pub submitted_wind_bands: Option<[bool; 3]>,
    /// Whether that view evaluated the display's long-wave cache.
    pub submitted_long_cache: Option<bool>,
    /// Whether the last history-advancing surface used its submitted predecessor.
    pub submitted_surface_history_valid: Option<bool>,
    /// Revision and target band variances drawn by the last submitted live-forcing view.
    pub submitted_forcing: Option<(u64, [f64; 4])>,
    /// Identifies the wave and shelter targets selected by the last submitted view.
    pub submitted_forcing_witness: Option<ForcingWitness>,
    /// Index count of the selected surface topology, before per-view culling.
    pub submitted_surface_indices: Option<usize>,
    /// Colour indices sent to the primary surface pipelines after ownership
    /// and view culling. Excludes the depth replay and separate hollow tiles.
    pub drawn_surface_indices: Option<usize>,
    /// Indices replayed for opaque sheet depth in the same surface pass.
    /// Zero on the single-draw path. Absent before submission.
    pub drawn_depth_indices: Option<usize>,
    /// Viewports requested by the last submitted water surface, in slot order.
    /// The outer option is absent when mirror resources were omitted.
    pub submitted_mirrors: Option<[Option<MirrorViewDraw>; 2]>,
    /// Whether the last submitted mirror selection used matching opaque depth.
    pub submitted_mirror_visibility: bool,
}
