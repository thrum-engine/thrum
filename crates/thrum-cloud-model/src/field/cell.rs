//! A lattice cell and the heap that can grow on it.
/// Stable hash-named cell, available to conformance and birth analysis.
#[derive(Clone, Copy, Debug)]
pub struct Cell {
    /// Site and generation identity.
    pub identity: [i64; 3],
    /// Birth weather second.
    pub birth: f64,
    /// Lifetime in seconds.
    pub life: f64,
    /// Centre in the air frame.
    pub centre: [f64; 2],
    /// Coverage threshold, uniform in 0..1.
    pub threshold: f64,
    pub(super) radius: f64,
    pub(super) depth: f64,
}

// Each half-width is bounded by this fraction of the air-frame pitch.
pub(super) const HALF_WIDTH: f64 = 1.12;

/// Where one heap stands, and its age.
#[derive(Clone, Copy, Debug)]
pub struct HeapedPlume {
    /// Bottom centre in the air frame, anchored at the condensation height.
    pub origin: [f64; 3],
    /// Horizontal half widths in the plume frame.
    pub half_width: [f64; 2],
    /// Fixed vertical extent of the support.
    pub height: f64,
    /// Cosine and sine of the rotation from plume to world frame.
    pub heading: [f64; 2],
    /// Index within the shared baked profiles.
    pub profile: usize,
    /// How much of its profile the heap has: less when it is young or the air is dry.
    pub strength: f64,
    /// Normalized age of this generation.
    pub age: f64,
}
