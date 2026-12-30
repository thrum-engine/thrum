//! A spatial body's motion, its codec, and its shape at a world scale.
use crate::{
    Collider3d, Data, Entity, Num, Rot3, Transform3d, Vec3,
    data::{DataReader, DataWriter, InvalidData},
    physics::motion::{Rigid, Seat},
    space3d::{Solid, coordinates::turn_of, from_point, point},
    vec3,
};
use thrum_core::{
    StableId,
    profile::{Number as N, StateDecode, StateEncode},
};
use thrum_dynamics3d::{
    Body, BodyKind, BodyShape, BodyState, CompoundShape, Mass, PartShape, Riding, ShapePart, Turn,
    Vector3, limbs::limb_owner,
};

/// A rigid body: how the entity's [`Collider3d`] moves.
///
/// `Body3d::dynamic()` is moved by the step, under gravity, forces and contacts.
/// `Body3d::kinematic()` is moved by a rule, and pushes without being pushed.
/// `Body3d::fixed()` never moves (`static` is a Rust keyword). The collider on the same
/// entity is the body's shape, with its offset, its turn and its parts, and a collider that is
/// a sensor makes a body that reports what it overlaps and touches nothing.
///
/// A rule changes a body by calling it: each call wakes the body's island, and a mutable
/// borrow that calls nothing wakes nothing, so a settled pile sleeps.
/// ```
/// use thrum::prelude::*;
/// fn rock(at: Vec3) -> impl Spawn {
///     (Transform3d::at(at.x, at.y, at.z), Body3d::dynamic().density(2).bounce(0.4), Collider3d::sphere(0.5))
/// }
/// let _ = rock(vec3(0, 4, 0));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body3d {
    /// The place and turn are the ones in the world after the last step, so the step sees a rule's
    /// write as a place that differs from it. Those of an attached entity are the solver's own,
    /// which its transform holds as near as its parents' turn and scale can say.
    pub(super) state: BodyState,
    /// Which collider, at which scale, the mass comes from. Zero until the body has met one.
    pub(super) shape: u64,
    density: Num,
    /// The mass the game gave, instead of one from the density.
    given_mass: Option<Num>,
    /// An acceleration a rule asked for, used and cleared by the next step.
    pub(super) acceleration: Vec3,
    /// How the entity stood on what it is attached to when the step last placed the body.
    pub(super) on: Option<Seat<Transform3d>>,
}

impl Body3d {
    fn of(kind: BodyKind) -> Self {
        let ball = BodyShape::Sphere { radius: N::ONE };
        let (origin, turn) = (Vector3::ZERO, Turn::IDENTITY);
        let made = match kind {
            BodyKind::Static => Body::fixed(ball, origin, turn),
            BodyKind::Kinematic => Body::kinematic(ball, origin, turn),
            BodyKind::Dynamic => Body::solid(ball, N::ONE, origin, turn),
        };
        Self {
            state: made.expect("a body before it has its shape").state(),
            shape: 0,
            density: Num::ONE,
            given_mass: None,
            acceleration: Vec3::ZERO,
            on: None,
        }
    }

    /// A body moved by the step, under gravity, forces and contacts.
    /// ```
    /// let _ = thrum::Body3d::dynamic();
    /// ```
    pub fn dynamic() -> Self {
        Self::of(BodyKind::Dynamic)
    }

    /// A body a rule moves, by its velocity or by writing its `Transform3d`. It pushes
    /// dynamic bodies and is not pushed or slowed by them.
    /// ```
    /// let _ = thrum::Body3d::kinematic();
    /// ```
    pub fn kinematic() -> Self {
        Self::of(BodyKind::Kinematic)
    }

    /// A static body, which never moves unless a rule writes its `Transform3d`.
    /// ```
    /// let _ = thrum::Body3d::fixed();
    /// ```
    pub fn fixed() -> Self {
        Self::of(BodyKind::Static)
    }

    /// Set the density, which with the collider gives a dynamic body its mass, its centre of
    /// mass and its inertia. It is 1 unless said.
    /// ```
    /// let _ = thrum::Body3d::dynamic().density(2);
    /// ```
    #[must_use]
    pub fn density(mut self, density: impl Into<Num>) -> Self {
        self.density = density.into();
        self.given_mass = None;
        self.shape = 0;
        self
    }

    /// Set the mass, by setting the density that gives it with the collider.
    /// ```
    /// let _ = thrum::Body3d::dynamic().mass(70);
    /// ```
    #[must_use]
    pub fn mass(mut self, mass: impl Into<Num>) -> Self {
        self.given_mass = Some(mass.into());
        self.shape = 0;
        self
    }

    /// Set the bounce: 0 keeps none of the speed of approach, 1 keeps all of it. What it touches
    /// has a bounce too, and the bouncier of the two decides.
    /// ```
    /// let _ = thrum::Body3d::dynamic().bounce(0.5);
    /// ```
    #[must_use]
    pub fn bounce(mut self, bounce: impl Into<Num>) -> Self {
        self.state.restitution = bounce.into().0;
        self
    }

    /// Set the friction, which is 0.6 unless said. A pair uses the square root of the product of
    /// the two, so one of zero slides on everything.
    /// ```
    /// let _ = thrum::Body3d::dynamic().friction(0.9);
    /// ```
    #[must_use]
    pub fn friction(mut self, friction: impl Into<Num>) -> Self {
        self.state.friction = friction.into().0;
        self
    }

    /// Set the damping of the linear and the angular velocity, per second.
    /// ```
    /// let _ = thrum::Body3d::dynamic().damping(0.1, 0.5);
    /// ```
    #[must_use]
    pub fn damping(mut self, linear: impl Into<Num>, angular: impl Into<Num>) -> Self {
        self.state.linear_damping = linear.into().0;
        self.state.angular_damping = angular.into().0;
        self
    }

    /// Set the body's share of gravity: 0 does not fall, 1 falls as the scene says.
    /// ```
    /// let _ = thrum::Body3d::dynamic().gravity_scale(0);
    /// ```
    #[must_use]
    pub fn gravity_scale(mut self, share: impl Into<Num>) -> Self {
        self.state.gravity_scale = share.into().0;
        self
    }

    /// A dynamic body that never turns, for a character: contacts and forces move it and
    /// do not tip it, and it keeps the rotation it was given.
    /// ```
    /// let _ = thrum::Body3d::dynamic().mass(70).upright();
    /// ```
    #[must_use]
    pub fn upright(mut self) -> Self {
        self.state = self.state.with_upright();
        self.shape = 0;
        self
    }

    /// Leave a ball to friction alone on a moving floor. Without this, what is round rides a
    /// kinematic body as it would roll on a floor that stands still: it stays where it rests on a
    /// deck that swings and goes round with a turntable. A real ball is left behind, with two
    /// sevenths of the speed that its floor gains.
    /// ```
    /// let _ = thrum::Body3d::dynamic().rolls_free();
    /// ```
    #[must_use]
    pub fn rolls_free(mut self) -> Self {
        self.state.riding = Riding::Free;
        self
    }

    /// Start with a velocity, in metres a second.
    /// ```
    /// let _ = thrum::Body3d::dynamic().moving(thrum::vec3(2, 0, 0));
    /// ```
    #[must_use]
    pub fn moving(mut self, velocity: Vec3) -> Self {
        self.state.linear = point(velocity);
        self.state.went = None;
        self
    }

    /// Start with a spin: the axis it turns about, as long as the turns a second.
    /// ```
    /// let _top = thrum::Body3d::dynamic().spinning(thrum::vec3(0, 0.5, 0));
    /// ```
    #[must_use]
    pub fn spinning(mut self, turns_a_second: Vec3) -> Self {
        if !self.state.is_upright() {
            self.state.angular = point(turns_a_second) * TAU;
            self.state.went = None;
        }
        self
    }

    /// The velocity of the body's centre of mass, in metres a second. That of a kinematic body
    /// which a rule moves by writing its `Transform3d` is how fast it went in the last step.
    /// ```
    /// assert_eq!(thrum::Body3d::dynamic().velocity(), thrum::Vec3::ZERO);
    /// ```
    pub fn velocity(&self) -> Vec3 {
        from_point(self.state.went.map_or(self.state.linear, |went| went[0]))
    }

    /// How fast the moving floor under a dynamic body took it along in the last step, where it stood:
    /// zero on a floor that stands still, in the air, and for a ball that a wall holds back. The
    /// body's own speed over its floor is its velocity less this.
    /// ```
    /// use thrum::prelude::*;
    /// fn steer(ball: &mut Body3d, want: Vec3) {
    ///     let rolls = ball.velocity() - ball.floor_velocity();
    ///     ball.accelerate((want - rolls) * 4);
    /// }
    /// ```
    pub fn floor_velocity(&self) -> Vec3 {
        from_point(self.state.rides)
    }

    /// The spin: the axis the body turns about, as long as the turns a second.
    /// ```
    /// assert_eq!(thrum::Body3d::dynamic().spin(), thrum::Vec3::ZERO);
    /// ```
    pub fn spin(&self) -> Vec3 {
        from_point(self.state.went.map_or(self.state.angular, |went| went[1])) / Num(TAU)
    }

    /// The mass of a dynamic body, from its collider and density or as given, or zero for
    /// a kinematic or fixed body. It is right from the spawn, before any step.
    /// ```
    /// fn heavy(body: &thrum::Body3d) -> bool { body.mass_now() > 10 }
    /// ```
    pub fn mass_now(&self) -> Num {
        if self.is_dynamic() {
            self.given_mass.unwrap_or(Num(self.state.mass()))
        } else {
            Num::ZERO
        }
    }

    /// Whether the body sleeps: its island has rested and the step skips it.
    /// ```
    /// assert!(!thrum::Body3d::dynamic().asleep());
    /// ```
    pub fn asleep(&self) -> bool {
        self.state.is_asleep()
    }

    /// Whether the body is dynamic.
    /// ```
    /// assert!(thrum::Body3d::dynamic().is_dynamic());
    /// ```
    pub fn is_dynamic(&self) -> bool {
        self.state.kind() == BodyKind::Dynamic
    }

    /// Whether the body is kinematic.
    /// ```
    /// assert!(thrum::Body3d::kinematic().is_kinematic());
    /// ```
    pub fn is_kinematic(&self) -> bool {
        self.state.kind() == BodyKind::Kinematic
    }

    /// Set the velocity, in metres a second, and wake the body's island. One of zero stops it, and
    /// what a moving floor gave it is gone too.
    /// ```
    /// fn hop(body: &mut thrum::Body3d) { body.set_velocity(thrum::vec3(0, 5, 0)); }
    /// ```
    pub fn set_velocity(&mut self, velocity: Vec3) {
        self.state.wake();
        if velocity == Vec3::ZERO {
            self.state.rides = Vector3::ZERO;
        }
        *self = self.moving(velocity);
    }

    /// Set the spin, about an axis as long as the turns a second, and wake the body's island.
    /// An upright body keeps no spin.
    /// ```
    /// fn twirl(body: &mut thrum::Body3d) { body.set_spin(thrum::vec3(0, 1, 0)); }
    /// ```
    pub fn set_spin(&mut self, turns_a_second: Vec3) {
        self.state.wake();
        *self = self.spinning(turns_a_second);
    }

    /// Push a dynamic body through its centre of mass for the next step, and wake its island.
    /// ```
    /// fn blow(body: &mut thrum::Body3d) { body.push(thrum::vec3(3, 0, 0)); }
    /// ```
    pub fn push(&mut self, force: Vec3) {
        self.state.wake();
        self.state.apply_force(point(force));
    }

    /// Push a dynamic body at a world point for the next step, which also turns it, and
    /// wake its island.
    /// ```
    /// fn shove(body: &mut thrum::Body3d, at: thrum::Vec3) { body.push_at(thrum::vec3(3, 0, 0), at); }
    /// ```
    pub fn push_at(&mut self, force: Vec3, at: Vec3) {
        self.state.wake();
        self.state.apply_force_at(point(force), point(at));
    }

    /// Change a dynamic body's velocity at once by an impulse through its centre of mass, and
    /// wake its island.
    /// ```
    /// fn kick(body: &mut thrum::Body3d) { body.impulse(thrum::vec3(0, 6, 0)); }
    /// ```
    pub fn impulse(&mut self, impulse: Vec3) {
        self.state.wake();
        self.state.apply_impulse(point(impulse));
    }

    /// Change a dynamic body's velocity at once by an impulse at a world point, which also
    /// turns it, and wake its island.
    /// ```
    /// fn strike(body: &mut thrum::Body3d, at: thrum::Vec3) { body.impulse_at(thrum::vec3(4, 0, 0), at); }
    /// ```
    pub fn impulse_at(&mut self, impulse: Vec3, at: Vec3) {
        self.state.wake();
        self.state.apply_impulse_at(point(impulse), point(at));
    }

    /// Accelerate a dynamic body in the next step, whatever its mass, as gravity does, and
    /// wake its island. A planet that pulls reads no mass.
    /// ```
    /// fn pull(body: &mut thrum::Body3d) { body.accelerate(thrum::vec3(-1, 0, 0)); }
    /// ```
    pub fn accelerate(&mut self, acceleration: Vec3) {
        self.state.wake();
        if self.is_dynamic() {
            self.acceleration += acceleration;
        }
    }

    /// Wake the body's island.
    /// ```
    /// fn rouse(body: &mut thrum::Body3d) { body.wake(); }
    /// ```
    pub fn wake(&mut self) {
        self.state.wake();
    }

    /// The body with the mass that a shape gives it, or why it cannot have one.
    pub(super) fn with_shape(mut self, collider: &Collider3d, scale: Num) -> Result<Self, String> {
        let shape = body_shape(collider, scale)?;
        let (origin, turn) = (Vector3::ZERO, Turn::IDENTITY);
        let made = match self.state.kind() {
            BodyKind::Static => Body::fixed(shape, origin, turn),
            BodyKind::Kinematic => Body::kinematic(shape, origin, turn),
            BodyKind::Dynamic => {
                let density = match self.given_mass {
                    Some(mass) => {
                        Mass::from_shape(&shape, N::ONE).map(|unit| mass.0 / unit.kilograms)
                    }
                    None => Ok(self.density.0),
                };
                density.and_then(|density| Body::solid(shape, density, origin, turn))
            }
        };
        let made = made.and_then(|made| {
            let upright = self.state.is_upright();
            let made = if upright { made.with_upright() } else { made };
            // A shape can be too small for its inertia to have an inverse that numbers hold.
            made.check().map(|()| made)
        });
        let made = made.map_err(|error| error.to_string())?;
        self.state = self.state.with_mass_of(&made.state());
        self.state.sensor = collider.is_sensor();
        self.shape = shape_id(collider, scale);
        Ok(self)
    }
}

pub(super) const TAU: N = N::literal(std::f32::consts::TAU);

/// A collider as a body's shape, at an entity's scale.
pub(super) fn body_shape(collider: &Collider3d, scale: Num) -> Result<BodyShape, String> {
    let size = scale.abs();
    let solid = |solid: Solid| match solid {
        Solid::Capsule(radius, half) if half > Num::ZERO => PartShape::Capsule {
            half_height: (half * size).0,
            radius: (radius * size).0,
        },
        // A capsule no taller than it is wide is a ball.
        Solid::Sphere(radius) | Solid::Capsule(radius, _) => PartShape::Sphere {
            radius: (radius * size).0,
        },
        Solid::Cuboid(half) => PartShape::Cuboid {
            half_extents: point(half * size),
        },
        Solid::Hull(hull) => hull.scaled(size),
    };
    if let [part] = collider.parts()
        && !matches!(part.solid, Solid::Hull(_))
        && part.offset == Vec3::ZERO
        && part.turn == Rot3::IDENTITY
    {
        return Ok(match solid(part.solid) {
            PartShape::Sphere { radius } => BodyShape::Sphere { radius },
            PartShape::Capsule {
                half_height,
                radius,
            } => BodyShape::Capsule {
                half_height,
                radius,
            },
            PartShape::Cuboid { half_extents } => BodyShape::Cuboid { half_extents },
            PartShape::Hull { .. } => unreachable!("a hull is a part of a compound"),
        });
    }
    let parts: Vec<_> = (0..)
        .zip(collider.parts())
        .map(|(id, part)| ShapePart {
            id,
            shape: solid(part.solid),
            offset: point(part.offset * scale),
            turn: turn_of(part.turn).to_unit_turn(),
        })
        .collect();
    CompoundShape::new(&parts)
        .map(BodyShape::Compound)
        .map_err(|error| error.to_string())
}

/// A number for the shape a collider has at a scale, never zero.
pub(super) fn shape_id(collider: &Collider3d, scale: Num) -> u64 {
    let mut digest = thrum_core::profile::Digest::default();
    let mut writer = DataWriter::new(&mut digest);
    for part in collider.parts() {
        part.write(&mut writer);
    }
    collider.is_sensor().write(&mut writer);
    scale.write(&mut writer);
    digest.finish().max(1)
}

pub(super) fn rotation_of(turn: Turn) -> Rot3 {
    Rot3::from_quaternion(vec3(Num(turn.x), Num(turn.y), Num(turn.z)), Num(turn.w))
}

impl Rigid for Body3d {
    type Collider = Collider3d;
    type Transform = Transform3d;
    const REMEDY: &'static str = "Give a Body3d a Collider3d of one to eight parts, each with a size, a Transform3d whose scale is not zero, and a density or mass above zero.";

    fn fault(body: Option<Self>, collider: Option<Collider3d>, at: Transform3d) -> Option<String> {
        let body = body?;
        let Some(collider) = collider else {
            return Some(String::from("a Body3d with no Collider3d"));
        };
        if let Some(why) = collider.fault() {
            return Some(format!("a Body3d whose Collider3d is refused: {why}"));
        }
        let shaped = body.with_shape(&collider, at.scale);
        let why = shaped.and_then(|body| body.state.check().map_err(|error| error.to_string()));
        why.err().map(|why| {
            if at.scale == Num::ONE {
                format!("a Body3d that is refused: {why}")
            } else {
                let scale = at.scale.f32();
                format!("a Body3d that is refused at a scale of {scale}: {why}")
            }
        })
    }

    fn shaped_by(self, collider: Collider3d, at: Transform3d) -> Self {
        let mut body = self.with_shape(&collider, at.scale).unwrap_or(self);
        body.state.position = point(at.position);
        body.state.turn = turn_of(at.rotation);
        body.on = None;
        body
    }

    fn reshaped_by(self, _: Option<Collider3d>, collider: Collider3d, at: Transform3d) -> Self {
        self.with_shape(&collider, at.scale).unwrap_or(self)
    }

    fn matches_collider(&self, collider: Collider3d, at: Transform3d) -> bool {
        self.shape == shape_id(&collider, at.scale)
    }

    fn needs_shaping(&self, old: &Self) -> bool {
        self.shape == 0
            || self.shape != old.shape
            || self.state.kind() != old.state.kind()
            || self.state.position != old.state.position
            || self.state.turn != old.state.turn
    }

    // The step sees that a body of any kind has another shape than it left there.
    fn mark_support_changed(&mut self) {}
}

impl Data for Body3d {
    const SPATIAL: bool = true;
    const SCHEMA: &'static str = "thrum::Body3d";
    const FORMER_SCHEMA: &'static str =
        "thrum::physics3d::Body3d(thrum-dynamics3d state, shape, density, mass, acceleration, on)";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = 512;

    fn same_encoding(&self, other: &Self) -> bool {
        let digest = |body: &Self| {
            let mut digest = thrum_core::profile::Digest::default();
            body.write(&mut DataWriter::new(&mut digest));
            digest.finish()
        };
        // Bodies that differ need no digest to say so. Equal ones may still differ in a zero's sign.
        self == other && digest(self) == digest(other)
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.state.encode(writer.digest);
        self.shape.write(writer);
        self.density.write(writer);
        self.given_mass.write(writer);
        self.acceleration.write(writer);
        self.on.write(writer);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Ok(Self {
            state: BodyState::decode(reader.0).map_err(|_| InvalidData)?,
            shape: reader.field("shape")?,
            density: reader.field("density")?,
            given_mass: reader.field("given_mass")?,
            acceleration: reader.field("acceleration")?,
            on: reader.field("on")?,
        })
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        serde_json::json!({
            "kind": match self.state.kind() {
                BodyKind::Static => "fixed",
                BodyKind::Kinematic => "kinematic",
                BodyKind::Dynamic => "dynamic",
            },
            "asleep": self.asleep(),
            "velocity": self.velocity().dev_read(),
            "spin": self.spin().dev_read(),
            "mass": self.mass_now().dev_read(),
            "upright": self.state.is_upright(),
            "sensor": self.state.sensor,
            "bounce": Num(self.state.restitution).dev_read(),
            "friction": Num(self.state.friction).dev_read(),
            "rolls_free": self.state.riding == Riding::Free,
            "floor_velocity": self.floor_velocity().dev_read(),
        })
    }
}
impl crate::Component for Body3d {}
impl crate::data::WritableComponent for Body3d {
    const BUFFERED: bool = true;
    type Edit = Self;
}
impl crate::data::FrameComponent for Body3d {}

/// The entity whose body this is, or whose limb.
pub(super) fn whose(id: StableId) -> Entity {
    Entity(limb_owner(id).0)
}
