//! The three disjoint sets the movement and perception passes borrow.
use super::{actor::Walker3d, senses::Senses3d};
use crate::{Body3d, Collider3d, Entity, Query, Transform3d, Without};

/// The step's walkers, whose references each have a lifetime of their own.
pub(super) type Walkers<'t, 'a, 'b, 'c, 'd, 'e> = Query<
    't,
    (
        Entity,
        &'a mut Walker3d,
        &'b mut Transform3d,
        &'c Collider3d,
        Option<&'d Body3d>,
        Option<&'e mut Senses3d>,
    ),
>;

/// Everything else with a collider.
pub(super) type Others<'t, 'a, 'b, 'c> =
    Query<'t, (Entity, &'a Transform3d, &'b Collider3d, Option<&'c Body3d>), Without<Walker3d>>;

/// Whoever has senses and does not walk, such as a camera on a wall.
pub(super) type Watchers<'t, 'a, 'b, 'c> = Query<
    't,
    (
        Entity,
        &'a Transform3d,
        &'b mut Senses3d,
        Option<&'c Collider3d>,
    ),
    Without<Walker3d>,
>;
