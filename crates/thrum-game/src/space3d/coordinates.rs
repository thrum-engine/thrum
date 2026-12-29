//! Exact conversions shared by collider queries, hulls and rigid bodies.
use crate::{Num, Rot3, Vec3, vec3};
use thrum_core::profile::Number;
use thrum_dynamics3d::Turn;
use thrum_sim3d::Vector3;

pub(crate) fn point(at: Vec3) -> Vector3 {
    Vector3::new(at.x.0, at.y.0, at.z.0)
}

pub(crate) fn from_point(at: Vector3) -> Vec3 {
    let axis = |value: Number| Num(value);
    vec3(axis(at.x), axis(at.y), axis(at.z))
}

pub(crate) fn turn_of(rotation: Rot3) -> Turn {
    let (vector, real) = rotation.to_quaternion();
    let turn = Turn {
        w: real.0,
        x: vector.x.0,
        y: vector.y.0,
        z: vector.z.0,
    };
    // A turn the step gave comes back as it was, bit for bit.
    if turn.is_unit() {
        turn
    } else {
        Turn::new(turn.w, turn.x, turn.y, turn.z).unwrap_or(turn)
    }
}
