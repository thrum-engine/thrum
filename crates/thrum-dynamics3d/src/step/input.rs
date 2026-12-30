//! The world supplied to a tick, its limits and reasons it may refuse to advance.
use crate::{BodyEntry, CarEntry, JointEntry, JointId, body::vec_is_finite};
use std::fmt;
use thrum_core::{
    StableId,
    profile::{Number as N, StateEncode},
};
use thrum_sim3d::{FixedLevel, Vector3};

/// Overlap a resting contact is allowed.
pub(super) const SLOP: N = N::literal(0.005);
/// Gap within which a pair keeps contact points before either moves.
pub(super) const SPECULATIVE: N = N::literal(0.02);

/// Settings for one physics tick.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Settings {
    /// Tick duration in seconds.
    pub tick: N,
    /// Sub-steps per tick, from 1 to 64.
    pub substeps: u32,
    /// World gravity in metres per second squared.
    pub gravity: Vector3,
    /// Minimum summed normal impulse (N·s) required to emit a `Pressed` event.
    pub report_threshold: N,
    /// Declared maximum number of bodies admitted by a step.
    pub max_bodies: u32,
    /// Declared maximum number of active contact constraints admitted by a step.
    pub max_contact_pairs: u32,
    /// Declared maximum number of contact/sensor events emitted in one step.
    pub max_events: u32,
    /// A body is still while its furthest point keeps to within what this mean speed, in metres a
    /// second, covers in `sleep_delay`. A body that only rocks in place is still.
    pub sleep_speed: N,
    /// A group of touching bodies sleeps once every one has been still this many seconds.
    pub sleep_delay: N,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            tick: N::ONE / N::from_i32(60),
            substeps: 4,
            gravity: Vector3::new(N::ZERO, N::literal(-9.81), N::ZERO),
            report_threshold: N::literal(1.0e30),
            max_bodies: u32::MAX,
            max_contact_pairs: u32::MAX,
            max_events: u32::MAX,
            sleep_speed: N::literal(0.05),
            sleep_delay: N::literal(0.5),
        }
    }
}

impl Settings {
    /// Seconds in a sub-step.
    pub(super) fn substep(&self) -> N {
        self.tick / N::from_i32(i32::try_from(self.substeps).expect("bounded substeps"))
    }
}

/// What a surface is to what touches it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Material {
    /// Friction coefficient, finite and non-negative.
    pub friction: N,
    /// Restitution coefficient, finite and in `[0, 1]`.
    pub restitution: N,
}

/// Fixed-level collision geometry and surface material supplied to [`crate::BodyStep::step_with_level`].
#[derive(Clone, Copy)]
pub struct LevelInput<'a> {
    /// Immutable `SIM-3D` fixed level.
    pub level: &'a FixedLevel,
    /// Collision layer bitmask to visit.
    pub layers: u64,
    /// Surface friction coefficient (finite and non-negative).
    pub friction: N,
    /// Surface restitution coefficient (finite and in `[0, 1]`).
    pub restitution: N,
    /// Optional authoritative `u64` piece identities, one per `level.pieces()` entry and no two
    /// alike. Defaults to zero-based ordinals (`0, 1, 2, ...`) when `None`.
    ///
    /// Bodies asleep on a piece wake when its identity goes, and bodies near a new identity wake
    /// too. The step does not compare the pieces themselves, so a piece whose shape or place
    /// changes must take a new identity.
    ///
    /// With `None` the step sees only how many pieces there are. A change in their number wakes
    /// every sleeping body. Moving, reshaping, swapping or reordering pieces without changing
    /// their number is not noticed: a body asleep on one stays where it is, in mid-air if its
    /// floor has gone. Give identities to any level that changes while bodies stand on it.
    pub piece_ids: Option<&'a [u64]>,
    /// The material of each piece, one per `level.pieces()` entry. Every piece has the level's own
    /// `friction` and `restitution` when `None`. A piece whose material changes must take a new
    /// identity, as one whose shape does.
    pub materials: Option<&'a [Material]>,
}

impl LevelInput<'_> {
    /// Identity of the piece at a place in the level.
    pub(super) fn piece_id(&self, piece: usize) -> u64 {
        self.piece_ids.map_or(piece as u64, |ids| ids[piece])
    }

    /// Material of the piece at a place in the level.
    pub(super) fn material(&self, piece: usize) -> Material {
        let own = Material {
            friction: self.friction,
            restitution: self.restitution,
        };
        self.materials.map_or(own, |materials| materials[piece])
    }
}

/// The bodies of a world, the joints between them and the cars among them, as
/// [`crate::BodyStep::step_joined`] moves them.
pub struct Joined<'a> {
    /// Every body, in any order.
    pub bodies: &'a mut [BodyEntry],
    /// Every joint, in any order.
    pub joints: &'a mut [JointEntry],
    /// Every car, in any order. One whose body is not there or not dynamic does nothing.
    pub cars: &'a mut [CarEntry],
}

/// A step refused before it changed anything.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepError {
    /// Two bodies share a stable identity.
    Duplicate(StableId),
    /// A body is not finite, has an invalid pose/material, or has a placed part outside the domain.
    Body(StableId),
    /// Two joints share an identity, or a joint is one that cannot be: [`crate::Joint::check`]
    /// says why.
    Joint(JointId),
    /// Two cars share an identity, or a car is one that cannot be: [`crate::Car::check`] says why.
    Car(StableId),
    /// The tick, sub-steps, gravity, report threshold, sleep settings or level material is
    /// invalid, or the level's piece identities repeat or are not one for each piece.
    Settings,
    /// The body count exceeds the declared `Settings::max_bodies` capacity.
    BodyCapacity {
        /// Bodies supplied to the step.
        count: u32,
        /// Declared maximum allowed.
        limit: u32,
    },
    /// Active contact constraints exceed the declared `Settings::max_contact_pairs` capacity.
    ContactPairCapacity {
        /// Active contact constraints discovered in the step.
        count: u32,
        /// Declared maximum allowed.
        limit: u32,
    },
    /// Emitted events exceed the declared `Settings::max_events` capacity.
    EventCapacity {
        /// Events generated by the step.
        count: u32,
        /// Declared maximum allowed.
        limit: u32,
    },
}

impl fmt::Display for StepError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Duplicate(id) => write!(f, "duplicate body identity {}", id.0),
            Self::Body(id) => write!(f, "invalid body {}", id.0),
            Self::Joint(id) => write!(f, "invalid joint {} of {}", id.slot, id.owner.0),
            Self::Car(id) => write!(f, "invalid car {}", id.0),
            Self::Settings => f.write_str("invalid step settings"),
            Self::BodyCapacity { count, limit } => {
                write!(f, "body count {count} exceeds capacity limit {limit}")
            }
            Self::ContactPairCapacity { count, limit } => {
                write!(
                    f,
                    "contact pair count {count} exceeds capacity limit {limit}"
                )
            }
            Self::EventCapacity { count, limit } => {
                write!(f, "event count {count} exceeds capacity limit {limit}")
            }
        }
    }
}

impl std::error::Error for StepError {}

pub(super) fn validate(
    settings: &Settings,
    bodies: &[BodyEntry],
    level: Option<LevelInput<'_>>,
) -> Result<(), StepError> {
    let valid = settings.tick.is_finite()
        && settings.tick > N::ZERO
        && settings.substeps > 0
        && settings.substeps <= 64
        && vec_is_finite(settings.gravity)
        && settings.report_threshold.is_finite()
        && settings.report_threshold >= N::ZERO
        && settings.sleep_speed.is_finite()
        && settings.sleep_speed >= N::ZERO
        && settings.sleep_delay.is_finite()
        && settings.sleep_delay >= N::ZERO;
    if !valid {
        return Err(StepError::Settings);
    }
    if let Some(lv) = level {
        let own = Material {
            friction: lv.friction,
            restitution: lv.restitution,
        };
        let sound = |made: &Material| {
            made.friction.is_finite()
                && made.friction >= N::ZERO
                && made.restitution.is_finite()
                && made.restitution >= N::ZERO
                && made.restitution <= N::ONE
        };
        let lv_valid = sound(&own)
            && lv
                .materials
                .is_none_or(|made| made.len() == lv.level.pieces().len() && made.iter().all(sound))
            && lv
                .piece_ids
                .is_none_or(|ids| ids.len() == lv.level.pieces().len());
        if !lv_valid {
            return Err(StepError::Settings);
        }
    }
    let body_count = u32::try_from(bodies.len()).expect("body count fits u32");
    if body_count > settings.max_bodies {
        return Err(StepError::BodyCapacity {
            count: body_count,
            limit: settings.max_bodies,
        });
    }
    Ok(())
}
