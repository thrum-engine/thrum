//! Convert between SDK and simulation coordinates and report invalid geometry.

use crate::{Error, Num, Vec2, vec2};
use thrum_core::profile::Vector;

pub(crate) fn planar(point: Vec2) -> Vector {
    Vector {
        x: point.x.0,
        y: point.y.0,
    }
}

pub(crate) fn from_planar(point: Vector) -> Vec2 {
    vec2(Num(point.x), Num(point.y))
}

pub(crate) fn spatial_error(error: thrum_sim2d::QueryError) -> Error {
    Error::refused(
        "T0310",
        "Space2d",
        format!("invalid collision geometry: {error}"),
        "Use finite positions and nonnegative sizes within the collision domain.",
    )
}
