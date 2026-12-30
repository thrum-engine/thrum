//! Goals and the remembered observations that an order may carry.
use crate::{Entity, Num, Seconds, Vec3};

/// Somebody or something that was noticed, from [`Senses3d::sees`](crate::Senses3d::sees), [`Senses3d::lost`](crate::Senses3d::lost) and
/// [`Senses3d::heard`](crate::Senses3d::heard). Give the whole of it to an order of a [`Walker3d`](crate::Walker3d), as in
/// `walker.search(noise, 3)`, and he does not forget it on the way there.
/// ```
/// use thrum::prelude::*;
/// fn alarmed(senses: &Senses3d) -> bool {
///     senses.sees().is_some_and(|thief| thief.distance < 5 && thief.since > seconds(0.4))
/// }
/// ```
#[derive(crate::Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::Noticed3d", "walkers3d::senses")]
#[non_exhaustive]
pub struct Noticed3d {
    /// Who it is. A noise has nobody.
    /// ```
    /// use thrum::prelude::*;
    /// fn is_the_hero(thief: Noticed3d, hero: Entity) -> bool { thief.who == Some(hero) }
    /// ```
    pub who: Option<Entity>,
    /// Where: at the feet of somebody seen now, or where he was last known to be, or where it sounded.
    /// ```
    /// use thrum::prelude::*;
    /// fn look_there(walker: &mut Walker3d, noise: Noticed3d) { walker.stop(); walker.face(noise.place); }
    /// ```
    pub place: Vec3,
    /// How many metres off that was at the last [`step`](super::step).
    /// ```
    /// use thrum::prelude::*;
    /// fn caught(thief: Noticed3d) -> bool { thief.distance < 1.2 }
    /// ```
    pub distance: Num,
    /// How long he has been in sight, how long ago he was lost, or how long ago it sounded.
    /// ```
    /// use thrum::prelude::*;
    /// fn sure(thief: Noticed3d) -> bool { thief.since > seconds(0.4) }
    /// ```
    pub since: Seconds,
    /// Which memory of his it is, so that an order can keep it.
    pub(super) memory: u32,
    /// Whether somebody stands there now.
    pub(super) seen: bool,
}

/// Where an order sends a walker: a place, an entity, whose place it follows, or what somebody noticed.
/// ```
/// use thrum::prelude::*;
/// assert_eq!(Goal3d::from(vec3(1, 0, 2)), Goal3d::Place(vec3(1, 0, 2)));
/// ```
#[derive(crate::Data, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::Goal3d", "walkers3d")]
pub enum Goal3d {
    /// A place on the ground, or near it.
    /// ```
    /// use thrum::prelude::*;
    /// const HOME: fn(Vec3) -> Goal3d = Goal3d::Place;
    /// ```
    Place(Vec3),
    /// An entity, wherever it is.
    /// ```
    /// use thrum::prelude::*;
    /// const PREY: fn(Entity) -> Goal3d = Goal3d::Entity;
    /// ```
    Entity(Entity),
    /// Whom or what somebody noticed: to within a metre of whom he sees, and to the place of anybody or
    /// anything else, which he does not forget on the way.
    /// ```
    /// use thrum::prelude::*;
    /// const THIEF: fn(Noticed3d) -> Goal3d = Goal3d::Noticed;
    /// ```
    Noticed(Noticed3d),
}

impl Goal3d {
    /// The place it is, unless an entity has to be asked.
    pub(super) const fn place(&self) -> Option<Vec3> {
        match self {
            Self::Place(place) => Some(*place),
            Self::Entity(_) => None,
            Self::Noticed(noticed) => Some(noticed.place),
        }
    }
}

impl From<Vec3> for Goal3d {
    fn from(place: Vec3) -> Self {
        Self::Place(place)
    }
}

impl From<Entity> for Goal3d {
    fn from(entity: Entity) -> Self {
        Self::Entity(entity)
    }
}

impl From<Noticed3d> for Goal3d {
    fn from(noticed: Noticed3d) -> Self {
        Self::Noticed(noticed)
    }
}
