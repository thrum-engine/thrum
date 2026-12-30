//! Rigid bodies in 2D: a body beside an entity's collider, the step a scene names, and
//! the contacts it reports.
//!
//! The SDK keeps no body state of its own. A body's place, turn, velocities and sleep are
//! in its [`Body2d`] component, and every pair's contact, a contact with the level
//! included, is in a scene resource the step keeps. Both are world state, so the digest,
//! the undo journal, a recording and a late joiner's world image cover them. The step is
//! `thrum-sim2d`'s: [`step`] gathers the bodies and the level, calls it, and writes back.
//! ```
//! use thrum::prelude::*;
//! fn yard(scene: &mut Scene) {
//!     scene.physics2d(Physics2d::gravity(vec2(0, -9.8)));
//!     scene.rules(physics::step);
//! }
//! let _ = Game::new("yard").scene(yard);
//! ```
use std::any::TypeId;

use thrum_core::{
    StableId,
    profile::{Number as N, StateDecode, StateEncode, Vector},
};
use thrum_sim2d::{
    Shape,
    bodies::{
        Body, BodyEntry, BodyKind, BodyShape, BodyStep, ContactEventKind, Contacts, FixedBodies,
        Rotation, Settings, StepError, StepStats,
    },
};

use crate::definition::steps::STEP_NAME;
pub use crate::definition::steps::flat::{Contact2d, ContactKind, Physics2d};
#[cfg(not(thrum_flat))]
use crate::definition::steps::{DOORS3D_NAME, STEP3D_NAME, WALKERS3D_NAME};
use crate::{
    Angle, Collider2d, Data, Emit, Entity, Family, Level2d, Num, Query, Res, ResMut, Tick,
    Transform2d, Vec2,
    data::{DataReader, DataWriter, InvalidData, Stored},
    entity::family::Climb,
    space::{Geometry, from_planar, planar},
    transform::Transform as _,
    vec2,
};

mod body;
pub(crate) mod motion;
#[cfg(feature = "dev")]
mod resting;

pub use body::Body2d;
use body::{Kind, angle_of, rotation_of, shape_at, turns_to_radians};
#[cfg(feature = "dev")]
pub(crate) use resting::Resting;
pub(crate) mod rigid;

use motion::{MOVED, Moved, SETTINGS, Seat, refused};
#[cfg(feature = "multiplayer")]
pub(crate) use rigid::Hooks;
#[cfg(not(thrum_flat))]
pub(crate) use rigid::placed_fault;
pub(crate) use rigid::{Change, bodies, check_prefab};

/// Stable identities at and above this are the level's pieces, so a body always comes
/// first in a pair it makes with the level.
const LEVEL_BASE: u128 = 1 << 127;

/// How thick a one-way piece is to a body: a thin solid shelf below its top.
const SHELF: N = N::literal(0.1);

/// Every pair's contact, the level's included: the step's own world state. Beside it is what
/// the last step did, for a person or an agent to read, which is not part of the world.
/// ```
/// fn kept(contacts: &thrum::physics::PhysicsContacts) -> bool {
///     *contacts == thrum::physics::PhysicsContacts::default()
/// }
/// ```
#[doc(hidden)]
#[derive(Clone, Debug)]
pub struct PhysicsContacts {
    contacts: Contacts,
    last: StepStats,
}
impl PhysicsContacts {
    fn of(contacts: Contacts) -> Self {
        Self {
            contacts,
            last: StepStats::default(),
        }
    }
}
impl Default for PhysicsContacts {
    fn default() -> Self {
        Self::of(Contacts::editable())
    }
}
impl PartialEq for PhysicsContacts {
    fn eq(&self, other: &Self) -> bool {
        self.contacts == other.contacts
    }
}

impl Data for PhysicsContacts {
    fn provided() -> Option<Self> {
        Some(Self::default())
    }

    const SCHEMA: &'static str = "thrum::PhysicsContacts";
    const FORMER_SCHEMA: &'static str =
        "thrum::physics::PhysicsContacts(editable thrum-sim2d contacts)";
    const FORMER_SCHEMA_ID: u128 = crate::ids::schema_id(Self::FORMER_SCHEMA, &[]);
    const SAVED_ID: u128 = Self::FORMER_SCHEMA_ID;

    fn same_encoding(&self, other: &Self) -> bool {
        let digest = |contacts: &Self| {
            let mut digest = thrum_core::profile::Digest::default();
            contacts.contacts.encode(&mut digest);
            digest.finish()
        };
        digest(self) == digest(other)
    }

    fn write(&self, writer: &mut DataWriter<'_, '_>) {
        self.contacts.encode(writer.digest);
    }

    fn read(reader: &mut DataReader<'_, '_>) -> Result<Self, InvalidData> {
        Contacts::decode(reader.0)
            .map(Self::of)
            .map_err(|_| InvalidData)
    }

    /// What the last step did and each touching pair, the hardest pressed first.
    #[cfg(feature = "dev")]
    fn dev_read(&self) -> crate::ids::FieldValue {
        let last = &self.last;
        let mut pairs: Vec<Resting> = Vec::new();
        let loads = self.contacts.touching_loads();
        for ((a, b), (points, impulse)) in self.contacts.touching_pairs().zip(loads) {
            let impulse = f32::from_bits(impulse.to_bits());
            Resting::add(&mut pairs, (Entity(a.0), entity_of(b)), points, impulse);
        }
        serde_json::json!({
            "last_step": {
                "awake": last.awake, "asleep": last.asleep, "woke": last.woke, "slept": last.slept,
                "contacts": last.solved,
                "deepest_overlap": Num(last.deepest).dev_read(),
            },
            "resting": Resting::read(pairs),
        })
    }
}
impl crate::Resource for PhysicsContacts {}

#[derive(Default)]
struct Scratch {
    step: BodyStep,
    entries: Vec<BodyEntry>,
    level: LevelBodies,
    events: Vec<thrum_sim2d::bodies::ContactEvent>,
    carried: Vec<Carried>,
    /// Supports to retire together before the solver tests which islands wake.
    moved_supports: Vec<StableId>,
    /// The bodies whose entities are attached to others, in entity order.
    attached: Vec<Attached>,
    /// Each body's shape by its place among the bodies, with the geometry and scale it came from.
    shapes: Vec<(Geometry, Num, Option<BodyShape>)>,
    /// The places among the bodies of those that have no size in this tick.
    gone: Vec<usize>,
    places: Climb<Transform2d>,
}

/// A body whose entity is attached to another. The step moves it in the world, as it does every
/// body, and its transform is relative to its parent.
#[derive(Clone, Copy)]
struct Attached {
    /// Its place among the bodies.
    row: usize,
    /// Its place among those in the step, or `None` for one of no size.
    rank: Option<usize>,
    entity: Entity,
    parent: Entity,
    /// Where its parent stood when the step began.
    onto: Transform2d,
    /// Where its own transform had it when the step began.
    position: Vector,
    rotation: Rotation,
}

impl Attached {
    /// Its own transform as the step leaves it, relative to its parent at `onto`.
    fn settle(
        &self,
        body: &mut Body,
        mut own: Transform2d,
        onto: Transform2d,
        geometry: Geometry,
    ) -> Seat<Transform2d> {
        let kinematic = body.kind() == BodyKind::Kinematic;
        let carried = onto != self.onto;
        let went = body.position != self.position;
        // The solver's rounding alone does not turn a body that has no spin.
        let spun = body.rotation != self.rotation && !(kinematic && body.angular == N::ZERO);
        if went || spun || carried {
            let mut local = onto.local(Transform2d {
                position: from_planar(body.position),
                turn: angle_of(body.rotation, geometry),
                ..onto.compose(own)
            });
            if kinematic {
                // By the way it went, so that what the world's numbers round off far from the
                // origin does not add up on a parent that travels for an hour.
                let way = from_planar(body.position) - from_planar(self.position);
                let way = (Angle::ZERO - onto.turn).rotate(way);
                local.position = own.position + vec2(way.x / onto.scale, way.y / onto.scale);
            }
            // Under a parent scaled to nothing a body has no place to write.
            if Stored(local).is_finite() {
                if went || carried {
                    own.position = local.position;
                }
                if (spun || carried) && !body.is_upright() {
                    own.turn = local.turn;
                }
            }
        }
        if carried && body.is_upright() {
            body.rotation = rotation_of(onto.compose(own).turn, geometry);
        }
        Seat {
            parent: self.parent,
            onto,
            own,
        }
    }

    /// Give the entity what the step made of its body, if it was in the step, with its parent at
    /// `onto`. Returns its own transform.
    fn write(
        &self,
        stepped: Option<Body>,
        bodies: &mut Query<'_, (Entity, &mut Body2d, &mut Transform2d, &Collider2d)>,
        onto: Transform2d,
    ) -> Transform2d {
        let row = bodies.get_mut(self.entity);
        let (_, body2d, at, collider) = row.expect("a body the step was given");
        let Some(stepped) = stepped else {
            body2d.leave(onto.compose(at.pose()), collider.geometry());
            return at.pose();
        };
        body2d.body = stepped;
        let seat = self.settle(&mut body2d.body, at.pose(), onto, collider.geometry());
        if seat.own != at.pose() {
            at.replace(seat.own);
        }
        let stands = seat.place();
        body2d.placed = stands.position;
        body2d.turned = stands.turn;
        body2d.on = Some(seat);
        seat.own
    }
}

/// A kinematic body that a rule moved by writing its transform, or that went with its parent: the
/// step carries it across the tick and it ends exactly there.
#[derive(Clone, Copy)]
struct Carried {
    rank: usize,
    position: Vector,
    rotation: Rotation,
    linear: Vector,
    angular: N,
}

/// The static bodies of a level, for as long as the level stays as it is.
#[derive(Default)]
struct LevelBodies {
    /// Which level they are of, and its pieces.
    of: crate::level::FixedKey,
    bodies: FixedBodies,
}

impl LevelBodies {
    fn follow(&mut self, level: &Level2d<'_>) {
        if !self.of.matches(level) {
            let mut entries = Vec::new();
            level_bodies(level, &mut entries);
            level.look_at(entries.len());
            self.bodies = FixedBodies::new(entries);
            self.of.remember(level);
        }
    }
}

/// The level's fixed collision as static bodies: every solid piece on every layer.
fn level_bodies(level: &Level2d<'_>, entries: &mut Vec<BodyEntry>) {
    for (index, shape, feel, one_way) in level.fixed_shapes() {
        let id = StableId(LEVEL_BASE + index);
        let body = match shape {
            Shape::Box { minimum, maximum } => {
                let (bottom, top) = if one_way {
                    (maximum.y - SHELF, maximum.y)
                } else {
                    (minimum.y, maximum.y)
                };
                let half = Vector {
                    x: (maximum.x - minimum.x) / N::from_i32(2),
                    y: (top - bottom) / N::from_i32(2),
                };
                let centre = Vector {
                    x: minimum.x + half.x,
                    y: bottom + half.y,
                };
                Body::try_new(BodyKind::Static, BodyShape::Box { half }, N::ONE)
                    .map(|body| body.at(centre))
            }
            Shape::Capsule { start, end, radius } => {
                let along = Vector {
                    x: end.x - start.x,
                    y: end.y - start.y,
                };
                let length = (along.x * along.x + along.y * along.y).sqrt();
                let half_length = length / N::from_i32(2);
                let centre = Vector {
                    x: start.x + along.x / N::from_i32(2),
                    y: start.y + along.y / N::from_i32(2),
                };
                let radius = radius.max(SHELF / N::from_i32(2));
                let rotation = Rotation::from_direction(along).unwrap_or(Rotation::IDENTITY);
                let shape = if half_length > N::ZERO {
                    BodyShape::Capsule {
                        half_length,
                        radius,
                    }
                } else {
                    BodyShape::Circle { radius }
                };
                Body::try_new(BodyKind::Static, shape, N::ONE)
                    .map(|body| body.at(centre).turned(rotation))
            }
            Shape::Circle { centre, radius } => {
                Body::try_new(BodyKind::Static, BodyShape::Circle { radius }, N::ONE)
                    .map(|body| body.at(centre))
            }
        };
        if let Ok(body) = body {
            let body = body.with_friction(feel.friction.0).bounce(feel.bounce.0);
            entries.push(BodyEntry::new(id, body));
        }
    }
}

fn entity_of(id: StableId) -> Option<Entity> {
    (id.0 < LEVEL_BASE).then_some(Entity(id.0))
}

/// The rigid-body step, named once in a scene's rules: `scene.rules((forces,
/// physics::step, contacts))`. Forces a rule applies before it act in the same tick, and
/// a rule after it reads that tick's [`Contact2d`]s. It moves every body a tick, meets
/// the level's solid pieces, and writes each body's place and turn to its entity's
/// `Transform2d`.
/// ```
/// use thrum::prelude::*;
/// fn fall(scene: &mut Scene) {
///     scene.on_enter(|mut entities: Entities<'_>| {
///         entities.spawn((Transform2d::at(0, 5), Body2d::dynamic(), Collider2d::circle(0.5)));
///     });
///     scene.rules(physics::step);
/// }
/// let mut game = Game::new("Fall").scene(fall).test().unwrap();
/// game.step().unwrap();
/// ```
/// # Errors
/// A body is outside the world or is not a finite number.
#[expect(
    clippy::needless_pass_by_value,
    reason = "the SDK lends rule parameters by value"
)]
pub fn step(
    mut bodies: Query<'_, (Entity, &mut Body2d, &mut Transform2d, &Collider2d)>,
    physics: Res<'_, Physics2d>,
    mut contacts: ResMut<'_, PhysicsContacts>,
    mut events: Emit<'_, Contact2d>,
    mut around: Around<'_>,
    tick: Tick,
) -> crate::Result {
    let scratch = around.work.borrow::<Scratch>();
    run(
        scratch,
        &mut bodies,
        &physics,
        &mut contacts,
        &mut events,
        &around.level,
        &around.family,
        tick,
    )
}

impl Physics2d {
    fn settings(&self, dt: N) -> Settings {
        let mut settings = Settings::new(dt);
        settings.substeps = u32::from(self.substeps_now());
        settings.gravity = planar(self.gravity_now());
        settings.report_threshold = self
            .report_above_now()
            .map_or(N::literal(f32::MAX), |n| n.0);
        settings
    }
}

fn run(
    scratch: &mut Scratch,
    bodies: &mut Query<'_, (Entity, &mut Body2d, &mut Transform2d, &Collider2d)>,
    physics: &Physics2d,
    contacts: &mut PhysicsContacts,
    events: &mut Emit<'_, Contact2d>,
    level: &Level2d<'_>,
    family: &Family<'_>,
    tick: Tick,
) -> crate::Result {
    let dt = tick.dt().0;
    let settings = physics.settings(dt);
    scratch.entries.clear();
    scratch.carried.clear();
    scratch.moved_supports.clear();
    scratch.events.clear();
    scratch.attached.clear();
    scratch.gone.clear();
    let tree = family.tree();
    if tree.attached() {
        scratch.places.clear();
        for (row, (entity, ..)) in bodies.iter().enumerate() {
            if let Some(parent) = tree.parent(entity) {
                let own = |entity| family.own2d(entity);
                scratch.attached.push(Attached {
                    row,
                    rank: None,
                    entity,
                    parent,
                    onto: scratch.places.world(tree, parent, own),
                    position: Vector::default(),
                    rotation: Rotation::IDENTITY,
                });
            }
        }
    }

    let mut attached = scratch.attached.iter_mut().peekable();
    for (row, (entity, body2d, own, collider)) in bodies.iter().enumerate() {
        let geometry = collider.geometry();
        let hung = attached.next_if(|hung| hung.row == row);
        let seat = hung.as_ref().map(|hung| Seat {
            parent: hung.parent,
            onto: hung.onto,
            own: *own,
        });
        let at = seat.map_or(*own, Seat::place);
        let shape = known_shape(&mut scratch.shapes, row, geometry, at.scale);
        let resized = shape.is_none_or(|shape| body2d.body.shape() != shape);
        let shaped = shape.map(|shape| {
            if resized {
                body2d.shaped_as(shape)
            } else {
                body2d.body
            }
        });
        let Some(mut body) = shaped else {
            scratch.gone.push(row);
            continue;
        };
        let rank = scratch.entries.len();
        if let (Some(was), Some(now)) = (body2d.on, seat)
            && body2d.kind == Kind::Kinematic
            && was.parent == now.parent
            && was.onto.turn != now.onto.turn
        {
            // Its own velocity goes round with what it is attached to.
            let round = now.onto.turn - was.onto.turn;
            body.linear = planar(round.rotate(from_planar(body.linear)));
        }
        body.went = None;
        let mut stood = body;
        let left =
            !(at.position.same_encoding(&body2d.placed) && at.turn.same_encoding(&body2d.turned));
        let moved = Seat::moved(body2d.on, seat, left);
        if body2d.support_changed()
            || body2d.kind != Kind::Dynamic
                && (resized || moved == Some(Moved::Rehung) || left && body2d.kind == Kind::Fixed)
        {
            scratch.moved_supports.push(entity.stable());
        }
        if let Some(moved) = moved.filter(|_| left) {
            stood.position = planar(at.position);
            // The solver's own turn is nearer than one that has been through the transform.
            if body2d.kind != Kind::Dynamic || !at.turn.same_encoding(&body2d.turned) {
                stood.rotation = rotation_of(at.turn, geometry);
            }
            match body2d.kind {
                Kind::Kinematic if moved != Moved::Rehung => {
                    let (mut position, mut rotation) = (stood.position, stood.rotation);
                    let mut heading = at.turn;
                    if moved == Moved::WithParent {
                        (position, rotation) = stood.coasted(&settings);
                        heading = angle_of(rotation, geometry);
                    }
                    scratch.carried.push(Carried {
                        rank,
                        position,
                        rotation,
                        linear: body.linear,
                        angular: body.angular,
                    });
                    body.linear = Vector {
                        x: (position.x - body.position.x) / dt,
                        y: (position.y - body.position.y) / dt,
                    };
                    let turn = (heading - angle_of(body.rotation, geometry)).signed_turns();
                    body.angular = turns_to_radians(turn.0) / dt;
                    body.went = Some((body.linear, body.angular));
                }
                Kind::Kinematic | Kind::Fixed => body = stood,
                Kind::Dynamic => {
                    stood.wake();
                    body = stood;
                }
            }
        }
        if let Some(hung) = hung {
            hung.rank = Some(rank);
            (hung.position, hung.rotation) = (stood.position, stood.rotation);
        }
        let mut entry = BodyEntry::new(entity.stable(), body);
        entry.acceleration = planar(body2d.acceleration);
        scratch.entries.push(entry);
    }
    let count = scratch.entries.len();
    contacts
        .contacts
        .moved_supports(&mut scratch.moved_supports);
    scratch.level.follow(level);
    let stepped = scratch.step.step_among(
        &settings,
        &mut scratch.entries,
        &mut scratch.level.bodies,
        &mut contacts.contacts,
        &mut scratch.events,
    );
    level.look_at(scratch.level.bodies.given());
    stepped.map_err(|error| refusal(error, &scratch.entries))?;
    contacts.last = scratch.step.stats();
    if let Some(lost) = scratch.entries.iter().find(|entry| !entry.body.is_finite()) {
        return Err(refusal(StepError::Body(lost.id), &scratch.entries));
    }
    for carried in &scratch.carried {
        let body = &mut scratch.entries[carried.rank].body;
        body.position = carried.position;
        body.rotation = carried.rotation;
        body.linear = carried.linear;
        body.angular = carried.angular;
    }
    let mut carried = scratch.carried.iter().map(|c| c.rank).peekable();
    let mut attached = scratch.attached.iter().map(|a| a.row).peekable();
    let mut gone = scratch.gone.iter().peekable();
    let mut ranks = 0..count;
    for (row, (_, body2d, at, collider)) in bodies.iter_mut().enumerate() {
        let hung = attached.next_if_eq(&row).is_some();
        if gone.next_if_eq(&&row).is_some() {
            if !hung {
                body2d.leave(at.pose(), collider.geometry());
            }
            continue;
        }
        let rank = ranks.next().expect("a body the step was given");
        let body = scratch.entries[rank].body;
        let was_carried = carried.next_if_eq(&rank).is_some();
        body2d.acceleration = Vec2::ZERO;
        if hung {
            continue;
        }
        body2d.body = body;
        body2d.on = None;
        if was_carried || body2d.kind == Kind::Fixed {
            body2d.placed = at.position;
            body2d.turned = at.turn;
            continue;
        }
        let position = from_planar(body.position);
        let turn = if body.is_upright() {
            // Keep the exact turn the rule wrote, including on a teleport.
            at.turn
        } else {
            angle_of(body.rotation, collider.geometry())
        };
        if !(at.position.same_encoding(&position) && at.turn.same_encoding(&turn)) {
            at.position = position;
            at.turn = turn;
        }
        body2d.placed = position;
        body2d.turned = turn;
    }
    write_attached(scratch, bodies, family);
    for event in &scratch.events {
        let Some(a) = entity_of(event.a) else {
            continue;
        };
        events.send(Contact2d {
            kind: match event.kind {
                ContactEventKind::Begin => ContactKind::Began,
                ContactEventKind::Pressed => ContactKind::Pressed,
                ContactEventKind::End => ContactKind::Ended,
            },
            a,
            b: entity_of(event.b),
            point: from_planar(event.point),
            normal: from_planar(event.normal),
            speed: Num(event.speed),
            impulse: Num(event.impulse),
        });
    }
    Ok(())
}

/// [`shape_at`] of the body in this row, worked out again when either changes.
fn known_shape(
    shapes: &mut Vec<(Geometry, Num, Option<BodyShape>)>,
    row: usize,
    geometry: Geometry,
    scale: Num,
) -> Option<BodyShape> {
    if let Some((known, at, shape)) = shapes.get(row)
        && (*known, *at) == (geometry, scale)
    {
        return *shape;
    }
    let shape = shape_at(geometry, scale);
    shapes.truncate(row);
    shapes.push((geometry, scale, shape));
    shape
}

/// Give each attached body its place as a transform relative to its parent.
fn write_attached(
    scratch: &mut Scratch,
    bodies: &mut Query<'_, (Entity, &mut Body2d, &mut Transform2d, &Collider2d)>,
    family: &Family<'_>,
) {
    let Scratch {
        attached,
        entries,
        places,
        ..
    } = scratch;
    let stepped = |hung: &Attached| hung.rank.map(|rank| entries[rank].body);
    let dynamic =
        |hung: &Attached| stepped(hung).is_some_and(|body| body.kind() == BodyKind::Dynamic);
    // A kinematic or a fixed body goes on with its parent, wherever the step has taken that, and a
    // kinematic one by its own velocity as well.
    for hung in attached.iter().filter(|hung| !dynamic(hung)) {
        hung.write(stepped(hung), bodies, hung.onto);
    }
    // The solver says where a dynamic body is, whatever its parent did in the step. The parent
    // comes first, since it may be a body too.
    places.clear();
    for hung in attached.iter().filter(|hung| dynamic(hung)) {
        places.answer(family.tree(), hung.entity, |entity, onto| {
            let hung = attached.binary_search_by_key(&entity, |attached| attached.entity);
            let hung = hung.ok().map(|hung| &attached[hung]);
            let hung = hung.filter(|hung| dynamic(hung));
            let own = if let (Some(onto), Some(hung)) = (onto, hung) {
                hung.write(stepped(hung), bodies, onto)
            } else {
                let own = bodies.get(entity).map(|(_, _, at, _)| *at);
                let own = own.or_else(|| family.own2d(entity));
                own.unwrap_or(Transform2d::ORIGIN)
            };
            onto.map_or(own, |onto| onto.compose(own))
        });
    }
}

/// What the step reads besides bodies: the solid level, and what is attached to what.
/// ```
/// fn standing(_: thrum::physics::Around<'_>) {}
/// ```
#[doc(hidden)]
#[derive(crate::Params)]
pub struct Around<'w> {
    work: crate::__derive::StepWork<'w>,
    level: Level2d<'w>,
    family: Family<'w>,
}

/// Say which body the solver refused, and why.
fn refusal(error: StepError, entries: &[BodyEntry]) -> crate::Error {
    match error {
        StepError::Body(id) => {
            let body = entries.iter().find(|entry| entry.id == id);
            let why = match body.map(|entry| entry.body) {
                Some(body) if body.is_finite() => format!(
                    "its body reaches outside the world a step covers, from {:?}",
                    from_planar(body.position)
                ),
                _ => String::from(
                    "a place, turn, velocity or push of its body is not a finite number",
                ),
            };
            refused(STEP_NAME, entity_of(id), &why, MOVED)
        }
        StepError::Settings => refused(
            STEP_NAME,
            None,
            "the scene's Physics2d has a gravity or a report threshold that is not a finite number",
            SETTINGS,
        ),
        StepError::Duplicate(_) => refused(STEP_NAME, None, &error.to_string(), MOVED),
    }
}

impl<O> crate::rule::Invocation<O> {
    /// A function item's type, unlike its path, survives moving the engine implementation.
    /// A game function with the same final word stays in its own random stream.
    pub(crate) fn name_sdk_step(&mut self) {
        self.bind_step(step, STEP_NAME);
        #[cfg(not(thrum_flat))]
        self.bind_step(crate::physics3d::step, STEP3D_NAME);
        #[cfg(not(thrum_flat))]
        self.bind_step(crate::walkers3d::step, WALKERS3D_NAME);
        #[cfg(not(thrum_flat))]
        self.bind_step(crate::doors3d::step, DOORS3D_NAME);
    }

    fn bind_step<T: 'static>(&mut self, _: T, name: &'static str) {
        if self.identity.id() == Some(TypeId::of::<T>()) {
            self.is_own::<T>(name);
        }
    }
}
