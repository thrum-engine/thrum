//! A ray's first hit and the axis used to resolve travel along it.
use crate::Vector3;
use thrum_core::profile::Number;

/// First contact of a ray with a shape.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RayHit {
    /// Fraction of the supplied motion from zero through one.
    pub fraction: Number,
    /// Point on the ray, in world coordinates.
    pub point: Vector3,
    /// Unit direction out of the struck shape.
    pub normal: Vector3,
    /// Initial depth, or zero for an exterior hit.
    pub depth: Number,
}

pub(super) fn dominant_axis(motion: Vector3) -> Vector3 {
    let axis = Vector3::AXES
        .into_iter()
        .max_by(|a, b| {
            motion
                .dot(*a)
                .abs()
                .partial_cmp(&motion.dot(*b).abs())
                .expect("finite motion")
        })
        .expect("three axes");
    if motion.dot(axis) < Number::ZERO {
        -axis
    } else {
        axis
    }
}
