//! Shared units, thresholds and contact values for queries of the fixed
//! level, moving colliders, and character motion.

use thrum_core::profile::StateEncode;
use thrum_sim3d::{QueryError, RayHit, SweepHit};

use super::coordinates::{from_point, point};
use crate::{Angle, Entity, Error, Num, Vec3};

/// Shapes within this gap of each other are touching. It is the skin in which a move rests, so
/// whatever a character stands on or leans against touches it.
pub(crate) fn skin() -> Num {
    Num::ONE / thrum_sim3d::MOVE_SKIN_DENOMINATOR
}

pub(crate) fn ball(centre: Vec3, radius: Num) -> thrum_sim3d::Shape {
    thrum_sim3d::Shape::Sphere {
        center: point(centre),
        radius: radius.0,
    }
}

/// Whether every coordinate is a number the world can hold.
pub(crate) fn finite(at: Vec3) -> bool {
    [at.x, at.y, at.z].iter().all(|axis| axis.0.is_finite())
}

/// The least upward part of a normal that a slope no steeper than this has.
pub(crate) fn walkable(slope: Angle) -> Num {
    (slope.direction().x - Num::from(1) / 1_024).max(0)
}

/// One contact as the engine half gives it.
#[derive(Clone, Copy)]
pub(crate) struct Contact {
    pub(crate) fraction: Num,
    pub(super) point: Vec3,
    pub(crate) normal: Vec3,
    pub(super) depth: Num,
}

impl From<RayHit> for Contact {
    fn from(hit: RayHit) -> Self {
        Self {
            fraction: Num(hit.fraction),
            point: from_point(hit.point),
            normal: from_point(hit.normal),
            depth: Num(hit.depth),
        }
    }
}

impl From<SweepHit> for Contact {
    fn from(hit: SweepHit) -> Self {
        Self {
            fraction: Num(hit.fraction),
            point: from_point(hit.point),
            normal: from_point(hit.normal),
            depth: Num(hit.depth),
        }
    }
}

/// A query the engine half refused, by the call and the argument at fault.
pub(crate) fn query_error(call: &str, argument: &str, error: QueryError) -> Error {
    Error::refused(
        "T0310",
        format!("{call}, {argument}"),
        error.to_string(),
        "Use finite values, within 32,768 m of the origin and with no negative size.",
    )
}

pub(super) fn collider_error(entity: Entity, reason: String) -> Error {
    Error::refused(
        "T0310",
        format!("Collider3d of entity {entity}"),
        reason,
        "Use one to eight parts of finite size, within 32,768 m of the origin.",
    )
}
