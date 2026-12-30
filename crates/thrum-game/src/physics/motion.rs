//! The contract between each body component and the rule barrier.
//! It needs the final shape and pose, including any parent motion.
use crate::{Component, Data, Entity, Error, transform::Transform};

/// A rigid body component beside its collider and transform.
pub(crate) trait Rigid: Component + Copy {
    type Collider: Component + Copy;
    type Transform: Transform;
    /// What to do about a body that cannot be made.
    const REMEDY: &'static str;

    /// What is wrong with an entity's body and collider where they are, if anything.
    fn fault(
        body: Option<Self>,
        collider: Option<Self::Collider>,
        at: Self::Transform,
    ) -> Option<String>;
    /// The body with its shape, mass, place and turn from what it is spawned or replaced on.
    fn shaped_by(self, collider: Self::Collider, at: Self::Transform) -> Self;
    /// The body with the shape and mass of its entity's new collider, where it stood.
    fn reshaped_by(
        self,
        old: Option<Self::Collider>,
        collider: Self::Collider,
        at: Self::Transform,
    ) -> Self;
    /// Whether the body has the shape of this collider.
    fn matches_collider(&self, collider: Self::Collider, at: Self::Transform) -> bool;
    /// Whether a rule put another body in the place of `old`, which has to be shaped.
    fn needs_shaping(&self, old: &Self) -> bool;
    /// Say that a stationary support changed, so that what rests on it wakes.
    fn mark_support_changed(&mut self);
}

/// How a body whose entity is attached to another stands on it: the two transforms that its place
/// in the world was last worked out from. It tells the step a rule's write to the entity from the
/// parent's own motion, whatever the world's place rounds to.
#[derive(Data, Copy)]
#[thrum_schema("thrum::__internal::physics::Seat", "physics::rigid")]
pub(crate) struct Seat<T: Transform> {
    /// What the entity is attached to.
    pub(crate) parent: Entity,
    /// Where that stands in the world.
    pub(crate) onto: T,
    /// The entity's own transform, relative to it.
    pub(crate) own: T,
}

/// What moved a body since its last step.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Moved {
    /// A rule wrote the entity's own transform.
    Itself,
    /// What the entity is attached to moved, turned or grew, and the entity went with it.
    WithParent,
    /// The entity was attached or let go, and is in its new place without going there.
    Rehung,
}

impl<T: Transform> Seat<T> {
    /// The entity's place in the world.
    pub(crate) fn place(self) -> T {
        self.onto.compose(self.own)
    }

    /// What moved a body since it stood as `was`. The caller knows whether one that is attached to
    /// nothing has left its place.
    pub(crate) fn moved(was: Option<Self>, now: Option<Self>, left: bool) -> Option<Moved> {
        match (was, now) {
            (None, None) => left.then_some(Moved::Itself),
            (Some(was), Some(now)) if was.parent == now.parent => {
                if was.own.same_place(now.own) {
                    (was.onto != now.onto).then_some(Moved::WithParent)
                } else {
                    Some(Moved::Itself)
                }
            }
            _ => Some(Moved::Rehung),
        }
    }
}

/// What to do about a body that a step cannot move.
pub(crate) const MOVED: &str =
    "Correct the rule that moved the body last, and despawn a body that leaves the level.";
/// What to do about a scene's settings that a step cannot take.
pub(crate) const SETTINGS: &str = "Give the scene's physics, or the rule that changes it, a finite gravity and a report threshold of zero or more.";

/// Refuse a tick that no step can take.
pub(crate) fn refused(
    step: &str,
    entity: Option<Entity>,
    why: &str,
    remedy: &'static str,
) -> Error {
    let step = step.trim_start_matches("thrum::");
    let object = entity.map_or_else(
        || step.to_owned(),
        |entity| format!("{step}, entity {entity}"),
    );
    Error::refused("T0252", object, why, remedy)
}
