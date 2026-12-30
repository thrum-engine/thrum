//! What the scene sets and the 2D step reports.
use crate::{Data, Entity, Num, Vec2, vec2};

/// What the step steps with: gravity and the report threshold, which a rule may change,
/// and the sub-steps, which the scene sets.
///
/// A scene sets it with one line, `scene.physics2d(..)`. A scene that names the step and
/// sets nothing gets gravity of 9.81 units a second a second downward, four sub-steps and
/// no threshold, and with no threshold no press is reported.
/// ```
/// use thrum::prelude::*;
/// fn field(scene: &mut Scene) {
///     scene.physics2d(Physics2d::gravity(vec2(0, -2)).report_above(6));
///     scene.rules(physics::step);
/// }
/// let _ = Game::new("Field").scene(field).test().unwrap();
/// ```
#[derive(crate::Resource, Copy)]
#[thrum_schema("thrum::Physics2d", "physics")]
pub struct Physics2d {
    gravity: Vec2,
    report_above: Option<Num>,
    substeps: u8,
}

impl Default for Physics2d {
    fn default() -> Self {
        Self {
            gravity: vec2(0, -9.81),
            report_above: None,
            substeps: 4,
        }
    }
}

impl Physics2d {
    /// Gravity in units a second a second, four sub-steps and no report threshold.
    /// ```
    /// let _ = thrum::Physics2d::gravity(thrum::vec2(0, -9.81));
    /// ```
    pub fn gravity(gravity: Vec2) -> Self {
        Self {
            gravity,
            ..Self::default()
        }
    }

    /// Report a pressed contact in each tick a pair's normal impulse is above this.
    /// ```
    /// let _ = thrum::Physics2d::default().report_above(20);
    /// ```
    #[must_use]
    pub fn report_above(mut self, impulse: impl Into<Num>) -> Self {
        self.report_above = Some(impulse.into());
        self
    }

    /// Set the sub-steps a tick, 1 to 64; part of the rule set, so no rule changes it.
    /// ```
    /// let _ = thrum::Physics2d::default().substeps(8);
    /// ```
    #[must_use]
    pub fn substeps(mut self, substeps: u8) -> Self {
        self.substeps = substeps.clamp(1, 64);
        self
    }

    /// The gravity the step uses.
    /// ```
    /// assert_eq!(thrum::Physics2d::default().gravity_now(), thrum::vec2(0, -9.81));
    /// ```
    pub fn gravity_now(&self) -> Vec2 {
        self.gravity
    }

    /// Change the gravity from the next step.
    /// ```
    /// fn flip(mut physics: thrum::ResMut<'_, thrum::Physics2d>) { physics.set_gravity(thrum::vec2(0, 9.81)); }
    /// ```
    pub fn set_gravity(&mut self, gravity: Vec2) {
        self.gravity = gravity;
    }

    /// The report threshold, if the scene set one.
    /// ```
    /// assert_eq!(thrum::Physics2d::default().report_above_now(), None);
    /// ```
    pub fn report_above_now(&self) -> Option<Num> {
        self.report_above
    }

    /// Change the report threshold from the next step.
    /// ```
    /// fn louder(mut physics: thrum::ResMut<'_, thrum::Physics2d>) { physics.set_report_above(30); }
    /// ```
    pub fn set_report_above(&mut self, impulse: impl Into<Num>) {
        self.report_above = Some(impulse.into());
    }

    /// The sub-steps a tick.
    /// ```
    /// assert_eq!(thrum::Physics2d::default().substeps_now(), 4);
    /// ```
    pub fn substeps_now(&self) -> u8 {
        self.substeps
    }

    /// Keep the scene's sub-step count when a rule replaces the whole resource.
    pub(crate) fn keep_substeps(&mut self, substeps: u8) {
        self.substeps = substeps;
    }
}

/// What happened to a pair in a tick.
/// ```
/// fn touching(kind: thrum::ContactKind) -> bool { kind != thrum::ContactKind::Ended }
/// ```
#[derive(Data, Copy, Eq)]
#[thrum_schema("thrum::ContactKind", "physics")]
pub enum ContactKind {
    /// The pair began to touch.
    /// ```
    /// fn began(contact: &thrum::Contact2d) -> bool { contact.kind == thrum::ContactKind::Began }
    /// ```
    Began,
    /// The pair's normal impulse in the tick was above the scene's report threshold.
    /// ```
    /// fn pressed(contact: &thrum::Contact2d) -> bool { contact.kind == thrum::ContactKind::Pressed }
    /// ```
    Pressed,
    /// The pair stopped touching, or one of them is gone.
    /// ```
    /// fn ended(contact: &thrum::Contact2d) -> bool { contact.kind == thrum::ContactKind::Ended }
    /// ```
    Ended,
}

/// A contact the step reported, read with `Events<Contact2d>` in a rule after the step.
///
/// `a` is the entity with the lower identity and `b` the other, or `None` where `a` met
/// the level. Each carries a point, the normal from `a`, the speed of approach and the
/// normal impulse of the tick, so `impulse` is how hard the two met on any kind.
/// ```
/// use thrum::prelude::*;
/// fn hard(contacts: Events<'_, Contact2d>) -> usize {
///     contacts.read().filter(|c| c.kind == ContactKind::Pressed && c.impulse > 6).count()
/// }
/// ```
#[derive(crate::Event, Copy)]
#[thrum_schema("thrum::Contact2d", "physics")]
pub struct Contact2d {
    /// What happened.
    /// ```
    /// fn kind(contact: &thrum::Contact2d) -> thrum::ContactKind { contact.kind }
    /// ```
    pub kind: ContactKind,
    /// The entity with the lower identity.
    /// ```
    /// fn first(contact: &thrum::Contact2d) -> thrum::Entity { contact.a }
    /// ```
    pub a: Entity,
    /// The other entity, or `None` where `a` met the level.
    /// ```
    /// fn on_level(contact: &thrum::Contact2d) -> bool { contact.b.is_none() }
    /// ```
    pub b: Option<Entity>,
    /// The middle of the contact points, or zero for an end with no contact left.
    /// ```
    /// fn at(contact: &thrum::Contact2d) -> thrum::Vec2 { contact.point }
    /// ```
    pub point: Vec2,
    /// The normal from `a` toward `b`, or zero for an end with no contact left.
    /// ```
    /// fn from_a(contact: &thrum::Contact2d) -> thrum::Vec2 { contact.normal }
    /// ```
    pub normal: Vec2,
    /// The speed of approach along the normal. Never negative.
    /// ```
    /// fn struck(contact: &thrum::Contact2d) -> bool { contact.speed > 3 }
    /// ```
    pub speed: Num,
    /// The normal impulse the pair exchanged in the tick.
    /// ```
    /// fn hard(contact: &thrum::Contact2d) -> bool { contact.impulse > 6 }
    /// ```
    pub impulse: Num,
}

impl Contact2d {
    /// The one or two entities.
    /// ```
    /// fn both(contact: &thrum::Contact2d) -> usize { contact.entities().count() }
    /// ```
    pub fn entities(&self) -> impl Iterator<Item = Entity> + use<> {
        std::iter::once(self.a).chain(self.b)
    }

    /// Whether an entity is one of the pair.
    /// ```
    /// fn mine(contact: &thrum::Contact2d, me: thrum::Entity) -> bool { contact.involves(me) }
    /// ```
    pub fn involves(&self, entity: Entity) -> bool {
        self.a == entity || self.b == Some(entity)
    }

    /// The entity `me` met, or `None` where it met the level or is not in the pair.
    /// ```
    /// fn partner(contact: &thrum::Contact2d, me: thrum::Entity) -> Option<thrum::Entity> { contact.other(me) }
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
