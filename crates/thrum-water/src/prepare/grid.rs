//! Horizontal sample grids shared by surface geometry, the lens and the surf cache.
pub(crate) const SEA_RING_HALF_WIDTH: i32 = 32;
// A joined chart uses the same half-metre lattice as the sea throughout
// the near view. This keeps the two displaced triangulations coincident
// where the draw switches at the drowned edge.
pub(crate) const TIDAL_RING_HALF_WIDTHS: [i32; 4] = [184, 104, 64, 40];
pub(crate) const SURF_FINE_RING_HALF_WIDTH: i32 = 64;
pub(crate) const PLUNGE_RING_HALF_WIDTH: i32 = 32;
pub(crate) const SURF_HALF_METRE_RING_HALF_WIDTH: i32 = 240;
// Low retains the full quarter-metre mesh within 16 m. Its half-metre ring
// meets the metre grid at 40 m, reusing the centre of the same allocation.
pub(crate) const REDUCED_SURF_HALF_WIDTH: i32 = 80;
pub(crate) const SURF_METRE_RING_HALF_WIDTH: i32 = 128;
pub(crate) const SURF_TWO_METRE_RING_HALF_WIDTH: i32 = 72;
pub(crate) const SURF_FOUR_METRE_RING_HALF_WIDTH: i32 = 40;
pub(crate) const SURF_EIGHT_METRE_RING_HALF_WIDTH: i32 = 40;

/// A square of cells owned by the next finer ring, in this grid's coordinates.
#[derive(Clone, Copy, Default)]
pub(crate) struct RingHole {
    pub(crate) centre: [i32; 2],
    pub(crate) radius: i32,
}
impl RingHole {
    pub(crate) fn centred(radius: i32) -> Self {
        Self {
            centre: [0; 2],
            radius,
        }
    }
}

/// The raster and the lens must use the same rounded outermost vertices.
#[expect(
    clippy::cast_possible_truncation,
    reason = "mesh indices and GPU metres"
)]
pub(crate) fn inland_grid([min, max]: [[f64; 2]; 2]) -> ([i32; 2], [i32; 2], f32) {
    let span = (max[0] - min[0]).max(max[1] - min[1]);
    let spacing = 0.5_f32.max((span / 1024.0) as f32);
    let start = min.map(|x| (x / f64::from(spacing)).floor() as i32);
    let end = max.map(|x| (x / f64::from(spacing)).ceil() as i32);
    (start, end, spacing)
}
