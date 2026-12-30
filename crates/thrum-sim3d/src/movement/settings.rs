//! Collision sources, tolerances and floor classification for a kinematic move.
use crate::{
    ColliderIndex, FixedLevel, MAX_HALF_GAP_MOTION, QueryError, SweepGap, Vector3, vector::n,
};
use thrum_core::profile::{Number, StateEncode};

/// Maximum length of a requested kinematic motion, in world units.
pub const MAX_MOVE_MOTION: i32 = MAX_HALF_GAP_MOTION;

/// Denominator of the resting skin, twice the contact tolerance.
pub const MOVE_SKIN_DENOMINATOR: i32 = crate::CONTACT_TOLERANCE_DENOMINATOR / 2;

/// A collider index to meet during a move, with an optional self exclusion.
#[derive(Clone, Copy)]
pub struct MoveIndex<'a> {
    /// Index of one layer.
    pub index: &'a ColliderIndex,
    /// Slots excluded from this index only, such as the mover's own parts.
    pub omit: &'a [u32],
}

/// Fixed and indexed collision to meet during a move.
#[derive(Clone, Copy, Default)]
pub struct MoveScene<'a> {
    /// Fixed level and selected layers, if any.
    pub fixed: Option<(&'a FixedLevel, u64)>,
    /// Indexes in the order used to break contact ties.
    pub indexes: &'a [MoveIndex<'a>],
}

/// Up, slope limit and optional ground following distances.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MoveSettings {
    /// Unit up direction.
    pub up: Vector3,
    /// Cosine of the steepest walkable slope, from zero through one.
    pub slope_limit: Number,
    /// Maximum stair rise, from the floor the step begins on. Zero disables climbing. Within it a
    /// rounded mover also stands on the rim of a walkable face, however steep the contact, so it
    /// rolls over a stair's edge. A higher rim is a wall, however shallow the contact.
    pub step_height: Number,
    /// Maximum downward floor search. Zero disables snapping. With it, a mover that begins on a
    /// floor and does not rise spends no motion pressing into that floor: the snap holds it there.
    pub snap_distance: Number,
}

impl Default for MoveSettings {
    fn default() -> Self {
        Self {
            up: Vector3::AXES[1],
            slope_limit: n(3) / n(4),
            step_height: Number::ZERO,
            snap_distance: Number::ZERO,
        }
    }
}

/// Surface class relative to the move's up direction and slope limit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Surface {
    /// A walkable surface facing up.
    Floor,
    /// A surface facing down within the slope limit.
    Ceiling,
    /// A surface outside both slope cones.
    Wall,
}

impl MoveSettings {
    pub(super) fn validate(self, velocity: Vector3) -> Result<(), QueryError> {
        if !self.up.is_finite()
            || !velocity.is_finite()
            || ![self.slope_limit, self.step_height, self.snap_distance]
                .iter()
                .all(StateEncode::is_finite)
        {
            return Err(QueryError::NonFinite);
        }
        if (self.up.length() - Number::ONE).abs() > Number::ONE / n(1 << 20) {
            return Err(QueryError::MoveUpNotUnit);
        }
        if self.slope_limit < Number::ZERO || self.slope_limit > Number::ONE {
            return Err(QueryError::MoveSlopeOutsideRange);
        }
        if self.step_height < Number::ZERO || self.snap_distance < Number::ZERO {
            return Err(QueryError::MoveDistanceNegative);
        }
        Ok(())
    }

    pub(super) fn classify(self, normal: Vector3) -> Surface {
        let cosine = self.up.dot(normal);
        if cosine >= self.slope_limit {
            Surface::Floor
        } else if -cosine >= self.slope_limit {
            Surface::Ceiling
        } else {
            Surface::Wall
        }
    }

    pub(super) fn horizontal(self, motion: Vector3) -> Vector3 {
        motion - self.up * motion.dot(self.up)
    }
}

pub(super) fn skin() -> Number {
    Number::ONE / n(MOVE_SKIN_DENOMINATOR)
}

pub(super) fn ride() -> Number {
    SweepGap::Tolerance.units() * n(3) / n(4)
}
