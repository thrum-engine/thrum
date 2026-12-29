//! The motion of a bank at the chosen height and simulation time.
use bytemuck::{Pod, Zeroable};

/// How far below its highest billows the deepest hollow of the cloud is, in metres.
const DEEP: f32 = 40.0;
/// The wind that takes it along, in metres a second.
const WIND: [f32; 2] = [1.1, 0.4];

/// One picture's cloud. `cloud_sea/sea.wgsl` declares the same.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub(super) struct Sea {
    pub(super) top: f32,
    pub(super) deep: f32,
    pub(super) drift: [f32; 2],
}

impl Sea {
    pub(super) fn at(top: f32, seconds: f64) -> Option<Self> {
        top.is_finite().then(|| Self {
            top,
            deep: DEEP,
            drift: WIND.map(|wind| drifted(wind, seconds)),
        })
    }
}

/// How far the wind has gone.
#[expect(
    clippy::cast_possible_truncation,
    reason = "a distance that starts again long before a float is too coarse"
)]
fn drifted(wind: f32, seconds: f64) -> f32 {
    // The cloud jumps once in ten days.
    const ROUND: f64 = 1_000_000.0;
    (f64::from(wind) * seconds).rem_euclid(ROUND) as f32
}
