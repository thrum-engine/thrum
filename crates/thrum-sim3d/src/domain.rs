//! Limits and validation shared by shapes, bounds and motion queries.
use crate::{
    Vector3,
    predicates::{affine_within, sum},
    vector::n,
};
use std::fmt;
use thrum_core::profile::{Number, StateEncode};

/// Inclusive bound of the query domain on each axis, in world units.
pub const DOMAIN_BOUND: i32 = 32_768;

/// Invalid input to a collision query.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum QueryError {
    /// A coordinate or radius is not finite.
    NonFinite,
    /// A shape or query origin lies outside the domain.
    OutsideDomain,
    /// A radius is negative.
    NegativeRadius,
    /// A motion places an endpoint outside the domain.
    MotionOutsideDomain,
    /// A half-gap sweep exceeds the allowed motion length.
    HalfGapMotionTooLong,
    /// A triangle was supplied as the moving shape.
    TriangleMover,
    /// The nonzero half-edges of a cuboid are not perpendicular.
    SkewedCuboid,
    /// The axes of a hull have no volume or mirror it.
    FlatHull,
    /// The kinematic up direction is not a unit vector.
    MoveUpNotUnit,
    /// The kinematic slope limit is outside zero through one.
    MoveSlopeOutsideRange,
    /// The kinematic step height or snap distance is negative.
    MoveDistanceNegative,
}

impl fmt::Display for QueryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::NonFinite => "collision input is not finite",
            Self::OutsideDomain => "collision input is outside the query domain",
            Self::NegativeRadius => "collision radius is negative",
            Self::MotionOutsideDomain => "collision motion ends outside the query domain",
            Self::HalfGapMotionTooLong => "half-gap sweep exceeds 4,096 units",
            Self::TriangleMover => "a triangle cannot be the mover",
            Self::SkewedCuboid => "cuboid half-edges must be perpendicular",
            Self::FlatHull => "the axes of a hull must have a volume and not mirror it",
            Self::MoveUpNotUnit => "move up must be a unit vector",
            Self::MoveSlopeOutsideRange => "move slope cosine must be between zero and one",
            Self::MoveDistanceNegative => "move step height and snap distance must be nonnegative",
        })
    }
}

impl std::error::Error for QueryError {}

/// Maximum length of either motion or their difference for a half-gap sweep.
pub const MAX_HALF_GAP_MOTION: i32 = 4_096;

/// The denominator of the contact tolerance, expressed as its exact reciprocal.
pub const CONTACT_TOLERANCE_DENOMINATOR: i32 = 64;

/// Gap to stop within in a collision sweep.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SweepGap {
    /// The contact tolerance.
    Tolerance,
    /// Half the contact tolerance, used by the kinematic move.
    HalfTolerance,
}

impl SweepGap {
    /// The requested gap in world units.
    pub fn units(self) -> Number {
        let denominator = match self {
            Self::Tolerance => CONTACT_TOLERANCE_DENOMINATOR,
            Self::HalfTolerance => CONTACT_TOLERANCE_DENOMINATOR * 2,
        };
        Number::ONE / n(denominator)
    }
}

pub(super) fn validate_extent(
    center: Vector3,
    motion: Vector3,
    extents: [Vector3; 3],
) -> Result<(), QueryError> {
    validate_point(center)?;
    let [a, b, c] = extents;
    let bound = n(DOMAIN_BOUND);
    for (coordinate, displacement, edges) in [
        (center.x, motion.x, [a.x, b.x, c.x]),
        (center.y, motion.y, [a.y, b.y, c.y]),
        (center.z, motion.z, [a.z, b.z, c.z]),
    ] {
        let [a, b, c] = edges.map(Number::abs);
        if [a, b, c].into_iter().any(|extent| extent > bound) {
            return Err(QueryError::OutsideDomain);
        }
        for sign in [Number::ONE, -Number::ONE] {
            let at = sign * coordinate;
            let delta = sign * displacement;
            let rounded = (at + delta) + ((a + b) + c);
            // Away from a face the rounded sum already decides the result.
            // Near it, preserve the remainder in the sum of the input words.
            let margin = Number::ONE / n(32);
            if rounded > bound + margin
                || ((rounded - bound).abs() <= margin
                    && sum([at, delta, a, b, c, -bound]) > Number::ZERO)
            {
                return Err(QueryError::OutsideDomain);
            }
        }
    }
    Ok(())
}

pub(crate) fn validate_point(point: Vector3) -> Result<(), QueryError> {
    if !point.is_finite() {
        return Err(QueryError::NonFinite);
    }
    if point.max_component() > n(DOMAIN_BOUND) {
        return Err(QueryError::OutsideDomain);
    }
    Ok(())
}

/// Admit a placed coordinate only if both the stored point and the unrounded
/// sum of the input words fit. A term-wise bound avoids expansions far inside.
pub(crate) fn validate_affine_coordinate<const N: usize>(
    origin: Number,
    offsets: [(Number, Number); N],
    placed: Number,
) -> Result<(), QueryError> {
    let bound = n(DOMAIN_BOUND);
    if !placed.is_finite() || placed.abs() > bound {
        return Err(QueryError::OutsideDomain);
    }
    let maximum = offsets
        .iter()
        .fold(origin.abs(), |extent, &(scale, coordinate)| {
            extent + (scale * coordinate).abs()
        });
    // At most three products and three additions contribute to the stored
    // coordinate. This allowance covers their rounding even after cancellation.
    if placed.abs() + maximum / n(1 << 20) >= bound && !affine_within(origin, offsets, bound) {
        return Err(QueryError::OutsideDomain);
    }
    Ok(())
}
