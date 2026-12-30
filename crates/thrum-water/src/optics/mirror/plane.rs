//! Candidate reflecting planes and their horizontal extent along a camera ray.
use glam::DVec3;

// Use the same overscan for the secondary image and projected hull confidence.
pub(super) const VIEW_MARGIN: f32 = 1.25;
pub(super) const PLANE_TOLERANCE: f64 = 1.0;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct LevelKey {
    pub(super) body: usize,
    pub(super) band: usize,
    pub(super) hollows: bool,
}

pub(super) struct Level {
    pub(super) key: LevelKey,
    pub(super) height: f64,
    pub(super) pixels: u32,
    pub(super) receivers: u32,
    pub(super) sensitivity: f64,
    pub(super) samples: Vec<f64>,
    pub(super) has_film: bool,
}

pub(super) fn lattice_interval(
    origin: [f64; 2],
    end: [f64; 2],
    eye: DVec3,
    ray: DVec3,
    entry: f64,
    exit: f64,
) -> Option<(f64, f64)> {
    let (mut entry, mut exit) = (entry, exit);
    for (axis, coordinate) in [0, 2].into_iter().enumerate() {
        let start = eye[coordinate];
        let direction = ray[coordinate];
        if direction == 0.0 {
            if !(origin[axis]..=end[axis]).contains(&start) {
                return None;
            }
        } else {
            let a = (origin[axis] - start) / direction;
            let b = (end[axis] - start) / direction;
            entry = entry.max(a.min(b));
            exit = exit.min(a.max(b));
        }
    }
    (entry < exit).then_some((entry, exit))
}
