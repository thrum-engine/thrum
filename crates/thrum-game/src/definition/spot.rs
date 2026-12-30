//! A model-relative point. A screen resolves it only after posing the model.
use crate::{Entity, Vec3};

/// A place in a 3D scene: a [`Vec3`], a `[f32; 3]`, or a point of an entity's model
/// ([`on`](Self::on)).
///
/// It is not a number to read back. The place of a model is known only once every frame function
/// has run, so what takes a `Spot3d` finds it then.
///
/// ```
/// use thrum::prelude::*;
/// const MUZZLE: [f32; 3] = [0.0, 0.02, -0.32];
/// fn both(gun: Entity, hit: Vec3) -> [Spot3d; 2] { [Spot3d::on(gun, MUZZLE), hit.into()] }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot3d(pub(crate) Spot);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spot {
    At([f32; 3]),
    On(Entity, [f32; 3]),
}

impl Spot3d {
    /// The point this many metres to the right, up and back of the origin of an entity's model,
    /// where the picture shows the model. It grows with the model's scale.
    ///
    /// Of an entity that is gone it is the point where the entity last stood, for as long as a
    /// frame function can still read the events of that tick: an event can name a rocket that burst.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// fn exhaust(rocket: Entity) -> Spot3d { Spot3d::on(rocket, [0.0, 0.0, 0.4]) }
    /// ```
    pub const fn on(entity: Entity, point: [f32; 3]) -> Self {
        Self(Spot::On(entity, point))
    }
}

impl From<Vec3> for Spot3d {
    fn from(place: Vec3) -> Self {
        place.f32().into()
    }
}

impl From<[f32; 3]> for Spot3d {
    fn from(place: [f32; 3]) -> Self {
        Self(Spot::At(place))
    }
}
