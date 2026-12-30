//! Dimensions of the physical transform, cache and filtered wave fields.

/// Width of the supported physical transform.
#[expect(
    clippy::cast_possible_truncation,
    reason = "the model's fixed 256-square grid fits u32"
)]
pub const TRANSFORM_SIZE: u32 = thrum_sea_model::GRID_SIZE as u32;

/// Texel count of one physical cascade.
pub const PIXELS: u32 = TRANSFORM_SIZE * TRANSFORM_SIZE;
/// Number of long-wave cache levels.
pub const LEVELS: u32 = 8;
/// Minimum visual cache distance, in levels from the finest one.
pub const MIN_ACTIVE_CACHE_LEVELS: u32 = 6;
/// Width and height of a cache level.
pub const CACHE_SIZE: u32 = 128;
/// Maximum query batch size. Queries and cache use the same shader evaluator.
pub const MAX_QUERIES: u32 = 4096;
pub(super) const CASCADES: u32 = 3;
// Eleven real fields share six complex transforms. The last lane is unused.
pub(super) const PACKED_CHANNELS: u32 = 6;

pub(super) fn pack_dispatch_bands(mask: u32) -> (u32, u32) {
    let mut indices = 0;
    let mut count = 0;
    for band in 0..CASCADES {
        if mask & (1 << band) != 0 {
            indices |= band << (2 * count);
            count += 1;
        }
    }
    (indices, count)
}

/// Each wind or flow band stores the same five filtered fields.
pub(super) const PLANES: u32 = 5;
pub(super) const CASCADE_PLANES: u32 = CASCADES * PLANES;
pub(super) const FLOW_BANDS: u32 = 2;
pub(super) const FLOW_LAYERS: u32 = FLOW_BANDS * PLANES;

/// Uniform contraction bound admitted by the bounded GPU long-wave inversion.
/// The CPU oracle admits sums below one; 0.9 leaves a convergence margin for
/// the GPU's 256 iterations and metre-scale binary32 residual.
pub const LONG_WAVE_CONTRACTION_LIMIT: f64 = 0.9;
/// One snapped, world-addressed cache level. Unresolved components are excluded.
#[derive(Clone, Copy, Debug)]
pub struct CacheLevel {
    /// World x/z of the lower left texel edge, in metres.
    pub origin: [f64; 2],
    /// Metres per texel.
    pub texel: f64,
    /// Maximum represented wavenumber in radians/metre.
    pub max_wavenumber: f64,
}
