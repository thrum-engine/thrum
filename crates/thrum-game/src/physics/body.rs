//! A planar body's motion, its codec, and its shape at a world scale.
use super::motion::{Rigid, Seat};
use crate::{
    Angle, Collider2d, Data, Num, Transform2d, Vec2,
    data::{DataReader, DataWriter, InvalidData},
    space::{Geometry, from_planar, planar},
    vec2,
};
use thrum_core::profile::{Number as N, StateDecode, StateEncode, Vector};
use thrum_sim2d::bodies::{Body, BodyKind, BodyShape, Rotation};

/// How a body moves.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    Fixed,
    Kinematic,
    Dynamic,
}

impl Kind {
    fn engine(self) -> BodyKind {
        match self {
            Self::Fixed => BodyKind::Static,
            Self::Kinematic => BodyKind::Kinematic,
            Self::Dynamic => BodyKind::Dynamic,
        }
    }
    fn code(self) -> u8 {
        match self {
            Self::Fixed => 0,
            Self::Kinematic => 1,
            Self::Dynamic => 2,
        }
    }
}

/// A rigid body: how the entity's [`Collider2d`] moves.
///
/// `Body2d::dynamic()` is moved by the step, under gravity, forces and contacts.
/// `Body2d::kinematic()` is moved by a rule, and pushes without being pushed.
/// `Body2d::fixed()` never moves (`static` is a Rust keyword). The collider on the same
/// entity is the body's one shape, centred on the entity.
///
/// A rule changes a body by calling it: each call wakes the body's island, and a mutable
/// borrow that calls nothing wakes nothing, so a settled pile sleeps.
/// ```
/// use thrum::prelude::*;
/// fn rock(at: Vec2) -> impl Spawn {
///     (Transform2d::at(at.x, at.y), Body2d::dynamic().density(2).bounce(0.4), Collider2d::circle(0.5))
/// }
/// let _ = rock(vec2(0, 4));
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Body2d {
    pub(super) body: Body,
    pub(super) kind: Kind,
    /// Whether the body has met its collider: its mass, shape, place and turn are set.
    shaped: bool,
    density: Num,
    /// The mass the game gave, instead of one from the density.
    given_mass: Option<Num>,
    upright: bool,
    /// An acceleration a rule asked for, used and cleared by the next step.
    pub(super) acceleration: Vec2,
    /// The place and turn in the world that the step last gave the entity through its
    /// `Transform2d`, so the step sees a rule's write as a place that differs from it.
    pub(super) placed: Vec2,
    pub(super) turned: Angle,
    /// How the entity stood on what it is attached to when the step last placed the body.
    pub(super) on: Option<Seat<Transform2d>>,
}

impl Body2d {
    fn of(kind: Kind) -> Self {
        let placeholder = BodyShape::Circle { radius: N::ONE };
        Self {
            body: Body::try_new(kind.engine(), placeholder, N::ONE).expect("a placeholder body"),
            kind,
            shaped: false,
            density: Num::ONE,
            given_mass: None,
            upright: false,
            acceleration: Vec2::ZERO,
            placed: Vec2::ZERO,
            turned: Angle::ZERO,
            on: None,
        }
    }

    /// A body moved by the step, under gravity, forces and contacts.
    /// ```
    /// let _ = thrum::Body2d::dynamic();
    /// ```
    pub fn dynamic() -> Self {
        Self::of(Kind::Dynamic)
    }

    /// A body a rule moves, by its velocity or by writing its `Transform2d`. It pushes
    /// dynamic bodies and is not pushed or slowed by them.
    /// ```
    /// let _ = thrum::Body2d::kinematic();
    /// ```
    pub fn kinematic() -> Self {
        Self::of(Kind::Kinematic)
    }

    /// A static body, which never moves unless a rule writes its `Transform2d`.
    /// ```
    /// let _ = thrum::Body2d::fixed();
    /// ```
    pub fn fixed() -> Self {
        Self::of(Kind::Fixed)
    }

    /// Set the density, which with the collider gives a dynamic body its mass and inertia.
    /// It is 1 unless said.
    /// ```
    /// let _ = thrum::Body2d::dynamic().density(2);
    /// ```
    #[must_use]
    pub fn density(mut self, density: impl Into<Num>) -> Self {
        self.density = density.into();
        self.given_mass = None;
        self.shaped = false;
        self
    }

    /// Set the mass, by setting the density that gives it with the collider.
    /// ```
    /// let _ = thrum::Body2d::dynamic().mass(70);
    /// ```
    #[must_use]
    pub fn mass(mut self, mass: impl Into<Num>) -> Self {
        self.given_mass = Some(mass.into());
        self.shaped = false;
        self
    }

    /// Set the bounce: 0 keeps none of the speed of approach, 1 keeps all of it. What it touches
    /// has a bounce too, and the bouncier of the two decides.
    /// ```
    /// let _ = thrum::Body2d::dynamic().bounce(0.5);
    /// ```
    #[must_use]
    pub fn bounce(mut self, bounce: impl Into<Num>) -> Self {
        self.body.restitution = bounce.into().0;
        self
    }

    /// Set the friction, which is 0.6 unless said. A pair uses the square root of the product of
    /// the two, so one of zero slides on everything.
    /// ```
    /// let _ = thrum::Body2d::dynamic().friction(0.9);
    /// ```
    #[must_use]
    pub fn friction(mut self, friction: impl Into<Num>) -> Self {
        self.body.friction = friction.into().0;
        self
    }

    /// Set the damping of the linear and the angular velocity, per second.
    /// ```
    /// let _ = thrum::Body2d::dynamic().damping(0.1, 0.5);
    /// ```
    #[must_use]
    pub fn damping(mut self, linear: impl Into<Num>, angular: impl Into<Num>) -> Self {
        self.body.linear_damping = linear.into().0;
        self.body.angular_damping = angular.into().0;
        self
    }

    /// Set the body's share of gravity: 0 does not fall, 1 falls as the scene says.
    /// ```
    /// let _ = thrum::Body2d::dynamic().gravity_scale(0);
    /// ```
    #[must_use]
    pub fn gravity_scale(mut self, share: impl Into<Num>) -> Self {
        self.body.gravity_scale = share.into().0;
        self
    }

    /// A dynamic body that never turns, for a character: contacts and forces move it and
    /// do not tip it, and it keeps the turn it was given.
    /// ```
    /// let _ = thrum::Body2d::dynamic().mass(70).upright();
    /// ```
    #[must_use]
    pub fn upright(mut self) -> Self {
        self.upright = true;
        self.shaped = false;
        self.body.angular = N::ZERO;
        self
    }

    /// Leave a ball to friction alone on a moving floor. Without this, what is round rides a
    /// kinematic body as it would roll on a floor that stands still: it stays where it rests on a
    /// platform that swings. A real ball is left behind, with a third of the speed that its
    /// floor gains.
    /// ```
    /// let _ = thrum::Body2d::dynamic().rolls_free();
    /// ```
    #[must_use]
    pub fn rolls_free(mut self) -> Self {
        self.body.rolls_free = true;
        self
    }

    /// Start with a velocity, in units a second.
    /// ```
    /// let _ = thrum::Body2d::dynamic().moving(thrum::vec2(2, 0));
    /// ```
    #[must_use]
    pub fn moving(mut self, velocity: Vec2) -> Self {
        self.body.linear = planar(velocity);
        self.body.went = None;
        self
    }

    /// Start with a spin, in turns a second, anticlockwise.
    /// ```
    /// let _ = thrum::Body2d::dynamic().spinning(0.5);
    /// ```
    #[must_use]
    pub fn spinning(mut self, turns_a_second: impl Into<Num>) -> Self {
        if !self.upright {
            self.body.angular = turns_to_radians(turns_a_second.into().0);
            self.body.went = None;
        }
        self
    }

    /// The velocity, in units a second. That of a kinematic body which a rule moves by writing its
    /// `Transform2d` is how fast it went in the last step.
    /// ```
    /// assert_eq!(thrum::Body2d::dynamic().velocity(), thrum::Vec2::ZERO);
    /// ```
    pub fn velocity(&self) -> Vec2 {
        from_planar(self.body.went.map_or(self.body.linear, |went| went.0))
    }

    /// How fast the moving floor under a dynamic body took it along in the last step, where it stood:
    /// zero on a floor that stands still, in the air, and for a ball that a wall holds back. The
    /// body's own speed over its floor is its velocity less this.
    /// ```
    /// use thrum::prelude::*;
    /// fn steer(ball: &mut Body2d, want: Vec2) {
    ///     let rolls = ball.velocity() - ball.floor_velocity();
    ///     ball.accelerate((want - rolls) * 4);
    /// }
    /// ```
    pub fn floor_velocity(&self) -> Vec2 {
        from_planar(self.body.rides)
    }

    /// The spin, in turns a second, anticlockwise.
    /// ```
    /// assert_eq!(thrum::Body2d::dynamic().spin(), thrum::Num::ZERO);
    /// ```
    pub fn spin(&self) -> Num {
        let went = self.body.went.map_or(self.body.angular, |went| went.1);
        Num(radians_to_turns(went))
    }

    /// The mass of a dynamic body, from its collider and density or as given, or zero for
    /// a kinematic or fixed body. It is right from the spawn, before any step.
    /// ```
    /// fn heavy(body: &thrum::Body2d) -> bool { body.mass_now() > 10 }
    /// ```
    pub fn mass_now(&self) -> Num {
        if self.is_dynamic() {
            self.given_mass.unwrap_or(Num(self.body.mass()))
        } else {
            Num::ZERO
        }
    }

    /// Whether the body sleeps: its island has rested and the step skips it.
    /// ```
    /// assert!(!thrum::Body2d::dynamic().asleep());
    /// ```
    pub fn asleep(&self) -> bool {
        self.body.is_asleep()
    }

    /// Whether the body is dynamic.
    /// ```
    /// assert!(thrum::Body2d::dynamic().is_dynamic());
    /// ```
    pub fn is_dynamic(&self) -> bool {
        self.kind == Kind::Dynamic
    }

    /// Whether the body is kinematic.
    /// ```
    /// assert!(thrum::Body2d::kinematic().is_kinematic());
    /// ```
    pub fn is_kinematic(&self) -> bool {
        self.kind == Kind::Kinematic
    }

    /// Set the velocity, in units a second, and wake the body's island. One of zero stops it, and
    /// what a moving floor gave it is gone too.
    /// ```
    /// fn hop(body: &mut thrum::Body2d) { body.set_velocity(thrum::vec2(0, 5)); }
    /// ```
    pub fn set_velocity(&mut self, velocity: Vec2) {
        self.body.wake();
        if velocity == Vec2::ZERO {
            self.body.rides = Vector::default();
        }
        self.body.linear = planar(velocity);
        self.body.went = None;
    }

    /// Set the spin, in turns a second, and wake the body's island. An upright body
    /// keeps no spin.
    /// ```
    /// fn twirl(body: &mut thrum::Body2d) { body.set_spin(1); }
    /// ```
    pub fn set_spin(&mut self, turns_a_second: impl Into<Num>) {
        self.body.wake();
        if !self.upright {
            self.body.angular = turns_to_radians(turns_a_second.into().0);
            self.body.went = None;
        }
    }

    /// Push a dynamic body through its centre for the next step, and wake its island.
    /// ```
    /// fn blow(body: &mut thrum::Body2d) { body.push(thrum::vec2(3, 0)); }
    /// ```
    pub fn push(&mut self, force: Vec2) {
        if self.kind == Kind::Dynamic {
            self.body.apply_force(planar(force));
        } else {
            self.body.wake();
        }
    }

    /// Push a dynamic body at a world point for the next step, which also turns it, and
    /// wake its island.
    /// ```
    /// fn shove(body: &mut thrum::Body2d, at: thrum::Vec2) { body.push_at(thrum::vec2(3, 0), at); }
    /// ```
    pub fn push_at(&mut self, force: Vec2, point: Vec2) {
        if self.kind == Kind::Dynamic {
            self.body.apply_force_at(planar(force), planar(point));
            self.body.torque = if self.upright {
                N::ZERO
            } else {
                self.body.torque
            };
        } else {
            self.body.wake();
        }
    }

    /// Change a dynamic body's velocity at once by an impulse through its centre, and wake
    /// its island.
    /// ```
    /// fn kick(body: &mut thrum::Body2d) { body.impulse(thrum::vec2(0, 6)); }
    /// ```
    pub fn impulse(&mut self, impulse: Vec2) {
        if self.kind == Kind::Dynamic {
            self.body.apply_impulse(planar(impulse));
        } else {
            self.body.wake();
        }
    }

    /// Change a dynamic body's velocity at once by an impulse at a world point, which also
    /// turns it, and wake its island.
    /// ```
    /// fn strike(body: &mut thrum::Body2d, at: thrum::Vec2) { body.impulse_at(thrum::vec2(4, 0), at); }
    /// ```
    pub fn impulse_at(&mut self, impulse: Vec2, point: Vec2) {
        if self.kind == Kind::Dynamic {
            self.body.apply_impulse_at(planar(impulse), planar(point));
        } else {
            self.body.wake();
        }
    }

    /// Accelerate a dynamic body in the next step, whatever its mass, as gravity does, and
    /// wake its island. A well that pulls reads no mass.
    /// ```
    /// fn pull(body: &mut thrum::Body2d) { body.accelerate(thrum::vec2(-1, 0)); }
    /// ```
    pub fn accelerate(&mut self, acceleration: Vec2) {
        self.body.wake();
        if self.kind == Kind::Dynamic {
            self.acceleration += acceleration;
        }
    }

    /// Wake the body's island.
    /// ```
    /// fn rouse(body: &mut thrum::Body2d) { body.wake(); }
    /// ```
    pub fn wake(&mut self) {
        self.body.wake();
    }
}

impl Body2d {
    /// The density that gives the body its mass in a shape.
    fn density_as(&self, shape: BodyShape) -> N {
        match self.given_mass {
            Some(mass) if self.is_dynamic() => {
                let unit = Body::try_new(BodyKind::Dynamic, shape, N::ONE)
                    .map_or(N::ONE, |body| body.mass());
                mass.0 / unit
            }
            _ => self.density.0,
        }
    }

    /// The body with the shape its entity has in this tick, where it stood.
    pub(super) fn shaped_as(&self, shape: BodyShape) -> Body {
        let old = self.body;
        let Ok(made) = Body::try_new(self.kind.engine(), shape, self.density_as(shape)) else {
            return old;
        };
        let mut body = made
            .at(old.position)
            .turned(old.rotation)
            .bounce(old.restitution)
            .with_friction(old.friction)
            .moving(old.linear);
        body.angular = old.angular;
        body.force = old.force;
        body.torque = if self.upright { N::ZERO } else { old.torque };
        body.linear_damping = old.linear_damping;
        body.angular_damping = old.angular_damping;
        body.gravity_scale = old.gravity_scale;
        body.rolls_free = old.rolls_free;
        body.rides = old.rides;
        body.went = old.went;
        if self.upright { body.upright() } else { body }
    }

    /// Take a body of no size out of the world, at the place its entity has. Nothing that was asked
    /// of it is saved up for when it is back.
    pub(super) fn leave(&mut self, at: Transform2d, geometry: Geometry) {
        self.body.position = planar(at.position);
        self.body.rotation = rotation_of(at.turn, geometry);
        self.body.force = Vector::default();
        self.body.torque = N::ZERO;
        if self.kind == Kind::Dynamic {
            self.body.linear = Vector::default();
            self.body.angular = N::ZERO;
            self.body.rides = Vector::default();
        }
        self.body.went = None;
        self.acceleration = Vec2::ZERO;
        self.placed = at.position;
        self.turned = at.turn;
        self.on = None;
    }

    /// Whether a support changed since the last step.
    pub(crate) fn support_changed(&self) -> bool {
        self.kind != Kind::Dynamic && self.acceleration != Vec2::ZERO
    }
}

impl Rigid for Body2d {
    type Collider = Collider2d;
    type Transform = Transform2d;
    const REMEDY: &'static str =
        "Give a Body2d a Collider2d centred on its entity, and a polygon a Body2d.";

    fn fault(body: Option<Self>, collider: Option<Collider2d>, _: Transform2d) -> Option<String> {
        let mass = |body: Self| body.is_dynamic() && body.given_mass.unwrap_or(body.density) <= 0;
        fault(body.is_some(), collider).or_else(|| {
            let light = body.is_some_and(mass);
            light.then(|| String::from("a Body2d whose density or mass is not above zero"))
        })
    }

    fn shaped_by(mut self, collider: Collider2d, at: Transform2d) -> Self {
        // One of no size stays as it is until the step meets it with one.
        let Some(shape) = shape_at(collider.geometry(), at.scale) else {
            return self;
        };
        if Body::try_new(self.kind.engine(), shape, self.density_as(shape)).is_err() {
            return self;
        }
        let mut body = self.shaped_as(shape);
        body.position = planar(at.position);
        body.rotation = rotation_of(at.turn, collider.geometry());
        self.body = body;
        self.shaped = true;
        self.placed = at.position;
        self.turned = at.turn;
        self.on = None;
        self
    }

    /// The solver's place and the transform it was last seen at stay as they are, so the step
    /// still sees a transform edited in the same tick.
    fn reshaped_by(
        mut self,
        old_collider: Option<Collider2d>,
        collider: Collider2d,
        at: Transform2d,
    ) -> Self {
        let Some(shape) = shape_at(collider.geometry(), at.scale) else {
            return self;
        };
        // An insert may put back the same collider. A new local size and the
        // final world scale can also cancel out without changing the support.
        if self.shaped && self.body.shape() == shape {
            return self;
        }
        if Body::try_new(self.kind.engine(), shape, self.density_as(shape)).is_err() {
            return self;
        }
        let mut body = self.shaped_as(shape);
        if let Some(prev) = old_collider
            && quarter(prev.geometry()) != quarter(collider.geometry())
        {
            let turn = angle_of(body.rotation, prev.geometry());
            body.rotation = rotation_of(turn, collider.geometry());
        }
        self.body = body;
        self.shaped = true;
        self.mark_support_changed();
        self
    }

    /// Mark a support's shape as changed so the next step wakes sleeping islands
    /// previously resting on it or newly overlapped by it. Uses `acceleration`, which
    /// only dynamic bodies use for motion and `physics::step` clears each tick.
    fn mark_support_changed(&mut self) {
        if self.kind != Kind::Dynamic {
            self.acceleration = vec2(1, 0);
        }
    }

    fn needs_shaping(&self, old: &Self) -> bool {
        !self.shaped
            || self.body.shape() != old.body.shape()
            || self.kind != old.kind
            || !self.placed.same_encoding(&old.placed)
            || !self.turned.same_encoding(&old.turned)
    }

    fn matches_collider(&self, collider: Collider2d, at: Transform2d) -> bool {
        shape_at(collider.geometry(), at.scale).is_none_or(|shape| self.body.shape() == shape)
    }
}

pub(super) fn turns_to_radians(turns: N) -> N {
    turns * N::from_i32(2) * N::literal(std::f32::consts::PI)
}

fn radians_to_turns(radians: N) -> N {
    radians / (N::from_i32(2) * N::literal(std::f32::consts::PI))
}

/// A collider's geometry as a body's shape. A capsule stands up the entity's y axis, and
/// the step's lies along a body's own x axis, so the body is turned a quarter more.
pub(crate) fn body_shape(geometry: Geometry) -> Result<BodyShape, String> {
    let shape = match geometry {
        Geometry::Circle(radius) => BodyShape::Circle { radius: radius.0 },
        Geometry::Rect(half) => BodyShape::Box { half: planar(half) },
        Geometry::Capsule(radius, half) => BodyShape::Capsule {
            half_length: half.0,
            radius: radius.0,
        },
        Geometry::Polygon(points, count) => {
            if usize::from(count) > points.len() {
                return Err(format!("a polygon of {count} points, more than eight"));
            }
            let points: Vec<Vector> = points[..usize::from(count)]
                .iter()
                .map(|&point| planar(point))
                .collect();
            BodyShape::polygon(&points).map_err(|error| format!("{error}"))?
        }
    };
    if let BodyShape::Capsule { half_length, .. } = shape
        && half_length <= N::ZERO
    {
        // A capsule no longer than it is wide is a circle.
        return Ok(BodyShape::Circle {
            radius: match geometry {
                Geometry::Capsule(radius, _) => radius.0,
                _ => unreachable!("matched a capsule"),
            },
        });
    }
    Ok(shape)
}

fn quarter(geometry: Geometry) -> bool {
    matches!(geometry, Geometry::Capsule(_, half) if half > Num::ZERO)
}

/// The body's turn for an entity's turn.
pub(super) fn rotation_of(turn: Angle, geometry: Geometry) -> Rotation {
    let direction = turn.direction();
    let along = if quarter(geometry) {
        vec2(-direction.y, direction.x)
    } else {
        direction
    };
    Rotation::from_direction(planar(along)).unwrap_or(Rotation::IDENTITY)
}

/// The entity's turn for a body's turn.
pub(super) fn angle_of(rotation: Rotation, geometry: Geometry) -> Angle {
    let (cos, sin) = (Num(rotation.cos), Num(rotation.sin));
    if quarter(geometry) {
        Angle::of(vec2(sin, -cos))
    } else {
        Angle::of(vec2(cos, sin))
    }
}

impl Data for Body2d {
    const SCHEMA: &'static str = "thrum::Body2d";
    const FORMER_SCHEMA: &'static str = "thrum::physics::Body2d(thrum-sim2d body, kind, shaped, density, mass, upright, acceleration, placed, turned, on)";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;
    const MAX_ENCODED_BYTES: usize = 512;

    fn same_encoding(&self, other: &Self) -> bool {
        let digest = |body: &Self| {
            let mut digest = thrum_core::profile::Digest::default();
            body.write(&mut DataWriter::new(&mut digest));
            digest.finish()
        };
        digest(self) == digest(other)
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.body.encode(writer.digest);
        self.kind.code().write(writer);
        self.shaped.write(writer);
        self.density.write(writer);
        // No dynamic body has a mass of zero, so zero says that none was given.
        self.given_mass.unwrap_or(Num::ZERO).write(writer);
        self.upright.write(writer);
        self.acceleration.write(writer);
        self.placed.write(writer);
        self.turned.write(writer);
        self.on.write(writer);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        let body = Body::decode(reader.0).map_err(|_| InvalidData)?;
        let kind = match u8::read(reader)? {
            0 => Kind::Fixed,
            1 => Kind::Kinematic,
            2 => Kind::Dynamic,
            _ => return Err(InvalidData),
        };
        if body.kind() != kind.engine() {
            return Err(InvalidData);
        }
        Ok(Self {
            body,
            kind,
            shaped: reader.field("shaped")?,
            density: reader.field("density")?,
            given_mass: Some(reader.field("given_mass")?).filter(|&mass| mass != Num::ZERO),
            upright: reader.field("upright")?,
            acceleration: reader.field("acceleration")?,
            placed: reader.field("placed")?,
            turned: reader.field("turned")?,
            on: reader.field("on")?,
        })
    }

    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        serde_json::json!({
            "kind": match self.kind {
                Kind::Fixed => "fixed",
                Kind::Kinematic => "kinematic",
                Kind::Dynamic => "dynamic",
            },
            "asleep": self.asleep(),
            "velocity": self.velocity().dev_read(),
            "spin": self.spin().dev_read(),
            "mass": self.mass_now().dev_read(),
            "upright": self.upright,
            "bounce": Num(self.body.restitution).dev_read(),
            "friction": Num(self.body.friction).dev_read(),
            "rolls_free": self.body.rolls_free,
            "floor_velocity": self.floor_velocity().dev_read(),
        })
    }
}
impl crate::Component for Body2d {}
impl crate::data::WritableComponent for Body2d {
    const BUFFERED: bool = true;
    type Edit = Self;
}
impl crate::data::FrameComponent for Body2d {}

/// A body that its entity's scale leaves no larger than this, in units about its centre, has none.
/// It is less than the solver lets two bodies overlap, and the weight of a smaller one soon has no
/// inverse that a number holds.
const LEAST: Num = crate::num(0.004);

/// A collider's geometry as a body's shape at its entity's scale, or `None` when that is nothing.
pub(super) fn shape_at(geometry: Geometry, scale: Num) -> Option<BodyShape> {
    let scaled = geometry.scaled(scale);
    if scale != Num::ONE && scaled.reach() <= LEAST {
        return None;
    }
    let shape = body_shape(scaled).ok()?;
    let made = Body::try_new(BodyKind::Dynamic, shape, N::ONE);
    made.is_ok().then_some(shape)
}

/// What is wrong with an entity's body and collider, if anything: a body with no
/// collider, a body whose collider has an offset, a polygon of more than eight points or
/// that is not convex, or a polygon with no body.
fn fault(body: bool, collider: Option<Collider2d>) -> Option<String> {
    let Some(collider) = collider else {
        return body.then(|| String::from("a Body2d with no Collider2d"));
    };
    let geometry = collider.geometry();
    if let Geometry::Polygon(_, count) = geometry {
        if !body {
            return Some(String::from("a polygon Collider2d with no Body2d"));
        }
        if count > 8 {
            return Some(format!(
                "a polygon Collider2d of {count} points, more than eight"
            ));
        }
        if let Err(why) = body_shape(geometry) {
            return Some(format!("a polygon Collider2d that is refused: {why}"));
        }
    }
    if body && collider.offset_now() != Vec2::ZERO {
        return Some(String::from(
            "a Body2d whose Collider2d has an offset; a body's collider is centred on its entity",
        ));
    }
    if body {
        match body_shape(geometry) {
            Err(why) => return Some(format!("a Body2d whose collider is refused: {why}")),
            Ok(shape) => {
                if let Err(why) = Body::try_new(BodyKind::Dynamic, shape, N::ONE) {
                    return Some(format!("a Body2d whose collider is refused: {why:?}"));
                }
            }
        }
    }
    None
}
