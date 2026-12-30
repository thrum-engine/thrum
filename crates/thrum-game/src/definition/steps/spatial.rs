//! What the scene sets and the 3D steps report.
use super::flat::ContactKind;
use crate::{Entity, Num, Vec3, vec3};

/// What the step steps with: gravity and the report threshold, which a rule may change,
/// and the sub-steps, which the scene sets.
///
/// A scene sets it with one line, `scene.physics3d(..)`. A scene that names the step and
/// sets nothing gets gravity of 9.81 metres a second a second downward, four sub-steps and
/// no threshold, and with no threshold no press is reported.
/// ```
/// use thrum::prelude::*;
/// fn field(scene: &mut Scene) {
///     scene.physics3d(Physics3d::gravity(vec3(0, -2, 0)).report_above(6));
///     scene.rules(physics3d::step);
/// }
/// let _ = Game::new("Field").scene(field).test().unwrap();
/// ```
#[derive(crate::Resource, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::Physics3d", "physics3d")]
pub struct Physics3d {
    gravity: Vec3,
    report_above: Option<Num>,
    substeps: u8,
}

impl Default for Physics3d {
    fn default() -> Self {
        Self {
            gravity: vec3(0, -9.81, 0),
            report_above: None,
            substeps: 4,
        }
    }
}

impl Physics3d {
    /// Gravity in metres a second a second, four sub-steps and no report threshold.
    /// ```
    /// let _ = thrum::Physics3d::gravity(thrum::vec3(0, -9.81, 0));
    /// ```
    pub fn gravity(gravity: Vec3) -> Self {
        Self {
            gravity,
            ..Self::default()
        }
    }

    /// Report a pressed contact in each tick a pair's normal impulse is above this.
    /// ```
    /// let _ = thrum::Physics3d::default().report_above(20);
    /// ```
    #[must_use]
    pub fn report_above(mut self, impulse: impl Into<Num>) -> Self {
        self.report_above = Some(impulse.into());
        self
    }

    /// Set the sub-steps a tick, 1 to 64; part of the rule set, so no rule changes it.
    /// ```
    /// let _ = thrum::Physics3d::default().substeps(8);
    /// ```
    #[must_use]
    pub fn substeps(mut self, substeps: u8) -> Self {
        self.substeps = substeps.clamp(1, 64);
        self
    }

    /// The gravity the step uses.
    /// ```
    /// assert_eq!(thrum::Physics3d::default().gravity_now(), thrum::vec3(0, -9.81, 0));
    /// ```
    pub fn gravity_now(&self) -> Vec3 {
        self.gravity
    }

    /// Change the gravity from the next step.
    /// ```
    /// fn flip(mut physics: thrum::ResMut<'_, thrum::Physics3d>) { physics.set_gravity(thrum::vec3(0, 9.81, 0)); }
    /// ```
    pub fn set_gravity(&mut self, gravity: Vec3) {
        self.gravity = gravity;
    }

    /// The report threshold, if the scene set one.
    /// ```
    /// assert_eq!(thrum::Physics3d::default().report_above_now(), None);
    /// ```
    pub fn report_above_now(&self) -> Option<Num> {
        self.report_above
    }

    /// Change the report threshold from the next step.
    /// ```
    /// fn louder(mut physics: thrum::ResMut<'_, thrum::Physics3d>) { physics.set_report_above(30); }
    /// ```
    pub fn set_report_above(&mut self, impulse: impl Into<Num>) {
        self.report_above = Some(impulse.into());
    }

    /// The sub-steps a tick.
    /// ```
    /// assert_eq!(thrum::Physics3d::default().substeps_now(), 4);
    /// ```
    pub fn substeps_now(&self) -> u8 {
        self.substeps
    }

    /// Keep the scene's sub-step count when a rule replaces the whole resource.
    pub(crate) fn keep_substeps(&mut self, substeps: u8) {
        self.substeps = substeps;
    }
}

/// A contact the step reported, read with `Events<Contact3d>` in a rule after the step.
///
/// `a` is the entity with the lower identity and `b` the other, or `None` where `a` met
/// the level. Each carries a point, the normal from `a`, the speed of approach and the
/// normal impulse of the tick, so `impulse` is how hard the two met on any kind. Where one of
/// the two is a sensor, `sensor` is true and nothing pushed.
/// ```
/// use thrum::prelude::*;
/// fn hard(contacts: Events<'_, Contact3d>) -> usize {
///     contacts.read().filter(|c| c.kind == ContactKind::Pressed && c.impulse > 6).count()
/// }
/// ```
#[derive(crate::Event, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::Contact3d", "physics3d")]
pub struct Contact3d {
    /// What happened.
    /// ```
    /// fn kind(contact: &thrum::Contact3d) -> thrum::ContactKind { contact.kind }
    /// ```
    pub kind: ContactKind,
    /// The entity with the lower identity.
    /// ```
    /// fn first(contact: &thrum::Contact3d) -> thrum::Entity { contact.a }
    /// ```
    pub a: Entity,
    /// The other entity, or `None` where `a` met the level.
    /// ```
    /// fn on_level(contact: &thrum::Contact3d) -> bool { contact.b.is_none() }
    /// ```
    pub b: Option<Entity>,
    /// The middle of the contact points, or zero for an end with no contact left.
    /// ```
    /// fn at(contact: &thrum::Contact3d) -> thrum::Vec3 { contact.point }
    /// ```
    pub point: Vec3,
    /// The normal from `a` toward `b`, or zero for an end with no contact left.
    /// ```
    /// fn from_a(contact: &thrum::Contact3d) -> thrum::Vec3 { contact.normal }
    /// ```
    pub normal: Vec3,
    /// The speed of approach along the normal. Never negative.
    /// ```
    /// fn struck(contact: &thrum::Contact3d) -> bool { contact.speed > 3 }
    /// ```
    pub speed: Num,
    /// The normal impulse the pair exchanged in the tick.
    /// ```
    /// fn hard(contact: &thrum::Contact3d) -> bool { contact.impulse > 6 }
    /// ```
    pub impulse: Num,
    /// Whether one of the pair is a sensor, which reports an overlap and is not touched.
    /// ```
    /// fn entered(contact: &thrum::Contact3d) -> bool {
    ///     contact.sensor && contact.kind == thrum::ContactKind::Began
    /// }
    /// ```
    pub sensor: bool,
}

impl Contact3d {
    /// The one or two entities.
    /// ```
    /// fn both(contact: &thrum::Contact3d) -> usize { contact.entities().count() }
    /// ```
    pub fn entities(&self) -> impl Iterator<Item = Entity> + use<> {
        std::iter::once(self.a).chain(self.b)
    }

    /// Whether an entity is one of the pair.
    /// ```
    /// fn mine(contact: &thrum::Contact3d, me: thrum::Entity) -> bool { contact.involves(me) }
    /// ```
    pub fn involves(&self, entity: Entity) -> bool {
        self.a == entity || self.b == Some(entity)
    }

    /// The entity `me` met, or `None` where it met the level or is not in the pair.
    /// ```
    /// fn partner(contact: &thrum::Contact3d, me: thrum::Entity) -> Option<thrum::Entity> { contact.other(me) }
    /// ```
    pub fn other(&self, me: Entity) -> Option<Entity> {
        if self.a == me {
            self.b
        } else if self.b == Some(me) {
            Some(self.a)
        } else {
            None
        }
    }
}

/// How a scene's walkers are worked out, set with [`Scene::walkers3d`](crate::Scene::walkers3d).
/// ```
/// use thrum::prelude::*;
/// let mut scene = Scene::<()>::default();
/// scene.walkers3d(Walkers3d::default().in_full(800));
/// ```
#[derive(crate::Resource, Copy)]
#[thrum_spatial]
#[thrum_schema("thrum::Walkers3d", "walkers3d")]
pub struct Walkers3d {
    full: u32,
}

impl Default for Walkers3d {
    fn default() -> Self {
        Self { full: 400 }
    }
}

impl Walkers3d {
    pub(crate) const fn full(self) -> usize {
        self.full as usize
    }

    /// Steer this many walkers every tick, those nearest a player. The rest steer 15 times a second
    /// and glide between. It is 400 without this.
    /// ```
    /// use thrum::prelude::*;
    /// let _stadium = Walkers3d::default().in_full(2_000);
    /// ```
    #[must_use]
    pub const fn in_full(mut self, walkers: u32) -> Self {
        self.full = walkers;
        self
    }
}

/// That a scene names the doors' step.
/// ```
/// assert_eq!(thrum::doors3d::Hung, thrum::doors3d::Hung);
/// ```
#[doc(hidden)]
#[derive(crate::Resource, Copy, Default)]
#[thrum_spatial]
#[thrum_schema("thrum::Hung", "doors3d::leaf")]
pub struct Hung;
