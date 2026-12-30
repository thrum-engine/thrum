//! Rigid bodies in 3D: a body beside an entity's collider, the step a scene names, and the
//! contacts it reports. It is the twin of [`physics`](crate::physics), name for name.
//!
//! The SDK keeps no body state of its own. A body's place, turn, velocities and sleep are in
//! its [`Body3d`] component, its shape is the [`Collider3d`] beside it, and every pair's contact
//! is in a scene resource the step keeps. All are world state, so the digest, the undo journal,
//! a recording and a late joiner's world image cover them. The step is `thrum-dynamics3d`'s:
//! [`step`] gathers the bodies and the level, calls it, and writes back what moved.
//! ```
//! use thrum::prelude::*;
//! fn yard(scene: &mut Scene) {
//!     scene.physics3d(Physics3d::gravity(vec3(0, -9.8, 0)));
//!     scene.rules(physics3d::step);
//! }
//! let _ = Game::new("yard").scene(yard);
//! ```
mod body;
mod cars;
mod contacts;
pub use contacts::PhysicsContacts3d;
mod joints;
mod ragdoll;
mod rows;
use rows::Rows;
#[cfg(test)]
mod resource_tests;

use crate::space3d::coordinates::turn_of;
pub use body::Body3d;
use body::{TAU, body_shape, rotation_of, shape_id, whose};
use thrum_core::{
    StableId,
    profile::{Number as N, StateEncode},
};
#[cfg(feature = "dev")]
use thrum_dynamics3d::limbs::limb_owner;
use thrum_dynamics3d::{
    Body, BodyEntry, BodyKind, BodyState, BodyStep, ContactEvent, ContactEventKind, ContactPartner,
    Joined, LevelInput, Material, Settings, StepError, Turn, Vector3,
};

#[cfg(thrum_display)]
pub(crate) use self::cars::Rolling;
pub use self::cars::{Axle, Car, Wheel};
#[cfg(all(feature = "dev", thrum_display))]
pub(crate) use self::joints::name as joint_name;
pub use self::joints::{Ball3d, Broke3d, Hinge3d, Slide3d, Tether3d, Weld3d, drive::Joints};
pub use self::ragdoll::{Limbs, Ragdoll};
use crate::definition::steps::STEP3D_NAME;
pub use crate::definition::steps::spatial::{Contact3d, Physics3d};
pub(crate) use crate::ids::model::{Lies, Shown};
use crate::{
    Angle, Collider3d, ContactKind, Data, Emit, Entity, Family, Level3d, Num, Query, Res, ResMut,
    Tick, Transform3d, Vec3,
    data::Stored,
    entity::family::Climb,
    physics::motion::{MOVED, Moved, SETTINGS, Seat, refused},
    space::material::Feel,
    space3d::{from_point, point},
    transform::Transform as _,
};

/// Friction of the level's own pieces, as of a body that names none.
const GROUND_FRICTION: N = N::literal(0.6);

impl Physics3d {
    fn settings(&self, tick: N) -> Settings {
        let mut settings = Settings {
            tick,
            substeps: u32::from(self.substeps_now()),
            gravity: point(self.gravity_now()),
            ..Settings::default()
        };
        if let Some(threshold) = self.report_above_now() {
            settings.report_threshold = threshold.0;
        }
        settings
    }
}

#[derive(Default)]
struct Scratch {
    step: BodyStep,
    entries: Vec<BodyEntry>,
    /// What each entry's shape was made from, so that a resting world makes none again.
    shapes: Vec<(Collider3d, Num, u64)>,
    events: Vec<ContactEvent>,
    pieces: Vec<u64>,
    materials: Vec<Material>,
    carried: Vec<Carried>,
    /// The dynamic bodies that a rule put somewhere else.
    placed: Vec<usize>,
    moved: Vec<usize>,
    /// The bodies whose entities are attached to others, in entity order.
    attached: Vec<Attached>,
    places: Climb<Transform3d>,
    joints: joints::drive::Scratch,
    cars: cars::Scratch,
    ragdolls: ragdoll::Scratch,
}

/// A body whose entity is attached to another. The step moves it in the world, as it does every
/// body, and its transform is relative to its parent.
#[derive(Clone, Copy)]
struct Attached {
    entity: Entity,
    parent: Entity,
    /// Where its parent stood when the step began.
    onto: Transform3d,
    /// Its place among the step's entries. A body whose parents are too small to leave it a size
    /// has none: it is out of the world until they grow.
    rank: Option<usize>,
    /// Where its own transform had it when the step began.
    position: Vector3,
    turn: Turn,
}

impl Attached {
    /// Its own transform as the step leaves it, relative to its parent at `onto`.
    fn settle(
        &self,
        state: &mut BodyState,
        mut own: Transform3d,
        onto: Transform3d,
    ) -> Seat<Transform3d> {
        let carried = onto != self.onto;
        let (went, spun) = (state.position != self.position, state.turn != self.turn);
        if went || spun || carried {
            let mut local = onto.local(Transform3d {
                position: from_point(state.position),
                rotation: rotation_of(state.turn),
                ..onto.compose(own)
            });
            if state.kind() == BodyKind::Kinematic {
                // By the way it went, so that what the world's numbers round off far from the
                // origin does not add up on a parent that travels for an hour.
                let way = from_point(state.position - self.position);
                local.position = own.position + onto.rotation.inverse().rotate(way) / onto.scale;
            }
            if Stored(local).is_finite() {
                if went || carried {
                    own.position = local.position;
                }
                if (spun || carried) && !state.is_upright() {
                    own.rotation = local.rotation;
                }
            }
        }
        if carried && state.is_upright() {
            state.turn = turn_of(onto.compose(own).rotation);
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
        solved: Option<(&Body, u64)>,
        bodies: &mut Rows<'_, '_, '_, '_>,
        onto: Transform3d,
    ) -> Transform3d {
        let (_, body, at, _) = bodies.get(self.entity).expect("a body the step was given");
        let (was, own) = (*body, *at);
        let mut body = was;
        body.acceleration = Vec3::ZERO;
        if let Some((stepped, shape)) = solved {
            body.state = stepped.state();
            body.shape = shape;
            body.on = Some(self.settle(&mut body.state, own, onto));
        } else {
            body.state.clear_applied();
            body.on = None;
        }
        let now = body.on.map_or(own, |seat| seat.own);
        if body != was || now != own {
            let (_, row, at, _) = bodies.get_mut(self.entity).expect("the row just read");
            *row = body;
            if now != own {
                at.replace(now);
            }
        }
        now
    }
}

/// A kinematic body that a rule moved by writing its transform, or that went with its parent: the
/// step carries it across the tick and it ends exactly there.
#[derive(Clone, Copy)]
struct Carried {
    rank: usize,
    position: Vector3,
    turn: Turn,
    linear: Vector3,
    angular: Vector3,
}

/// The rigid-body step, named once in a scene's rules: `scene.rules((forces,
/// physics3d::step, contacts))`. Forces a rule applies before it act in the same tick, and
/// a rule after it reads that tick's [`Contact3d`]s. It moves every body a tick, meets
/// the level's solid pieces, and writes each body's place and turn to its entity's
/// `Transform3d`. The joints between the bodies, as a [`Hinge3d`], are solved in it too, and it
/// says with a [`Broke3d`] which of them broke. So are the wheels of a [`Car`], and the limbs of
/// a [`Ragdoll`] that is down.
///
/// A body that no step can move, as one that fell out of the world, stops the game with the
/// entity and the reason.
/// ```
/// use thrum::prelude::*;
/// fn fall(scene: &mut Scene) {
///     scene.on_enter(|mut entities: Entities<'_>| {
///         entities.spawn((Transform3d::at(0, 5, 0), Body3d::dynamic(), Collider3d::sphere(0.5)));
///     });
///     scene.rules(physics3d::step);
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
    mut bodies: Query<'_, (Entity, &mut Body3d, &mut Transform3d, &Collider3d)>,
    physics: Res<'_, Physics3d>,
    mut contacts: ResMut<'_, PhysicsContacts3d>,
    mut events: Emit<'_, Contact3d>,
    mut joints: Joints<'_>,
    level: Level3d<'_>,
    family: Family<'_>,
    tick: Tick,
) -> crate::Result {
    let settings = physics.settings(tick.dt().0);
    let scratch = joints.work.borrow::<Scratch>();
    scratch.step.spread(joints.workers.0);
    scratch.hang(&bodies, &family);
    scratch
        .ragdolls
        .begin(joints.ragdolls(&bodies), &level, family.tree())?;
    scratch.gather(&bodies, &settings)?;
    let shapes = &scratch.shapes;
    let scale = |rank: usize| shapes[rank].1.0;
    let away = |entity| scratch.ragdolls.has(entity) && joints.bodied.get(entity).is_some();
    scratch
        .joints
        .gather(&joints, &scratch.entries, scale, away)?;
    let placed = &scratch.placed;
    scratch
        .cars
        .gather(joints.cars.iter(), &scratch.entries, placed, scale)?;
    let (entries, held) = (&mut scratch.entries, &mut scratch.joints.entries);
    scratch.ragdolls.give(entries, held, settings.tick)?;
    scratch.run(&settings, &mut contacts, &level, tick)?;
    scratch.write(&mut bodies, &family);
    scratch.joints.write(&mut joints, scratch.step.breaks());
    joints.place_cars(&mut scratch.cars);
    let stepped = (&scratch.entries[..], &scratch.joints.entries[..]);
    let ragdolls = &mut scratch.ragdolls;
    ragdolls.write(stepped, settings.tick, |entity, doll, at, bodied| {
        joints.place_ragdoll(&mut bodies, entity, doll, at, bodied);
    });
    for event in &scratch.events {
        events.send(report(event));
    }
    Ok(())
}

impl Scratch {
    /// Find the bodies that are attached to something, and where that stands.
    fn hang(&mut self, bodies: &Rows<'_, '_, '_, '_>, family: &Family<'_>) {
        self.attached.clear();
        let tree = family.tree();
        if !tree.attached() {
            return;
        }
        self.places.clear();
        for (entity, ..) in bodies.iter() {
            if let Some(parent) = tree.parent(entity) {
                let own = |entity| family.own3d(entity);
                self.attached.push(Attached {
                    entity,
                    parent,
                    onto: self.places.world(tree, parent, own),
                    rank: None,
                    position: Vector3::ZERO,
                    turn: Turn::IDENTITY,
                });
            }
        }
    }

    /// Join each body to its shape, with what the rules since the last step did to it.
    fn gather(&mut self, bodies: &Rows<'_, '_, '_, '_>, settings: &Settings) -> crate::Result {
        self.carried.clear();
        self.placed.clear();
        // The limbs that the last step had after them.
        self.entries.truncate(self.shapes.len());
        let mut rank = 0;
        let mut attached = self.attached.iter_mut().peekable();
        for (entity, body, own, collider) in bodies.iter() {
            let hung = attached.next_if(|hung| hung.entity == entity);
            if self.ragdolls.has(entity) {
                continue;
            }
            let seat = hung.as_ref().map(|hung| Seat {
                parent: hung.parent,
                onto: hung.onto,
                own: *own,
            });
            let at = seat.map_or(*own, Seat::place);
            let known = self.shapes.get(rank).filter(|(shape, scale, _)| {
                scale.same_encoding(&at.scale) && shape.same_encoding(collider)
            });
            let known = known.map(|&(_, _, id)| id);
            let id = known.unwrap_or_else(|| shape_id(collider, at.scale));
            let refuse = |why: String| {
                let why = format!("its collider at a scale of {}: {why}", at.scale.f32());
                refused(STEP3D_NAME, Some(entity), &why, RESIZED)
            };
            let mut state = body.state;
            if body.shape != id {
                state = match body.with_shape(collider, at.scale) {
                    Ok(shaped) => shaped.state,
                    // What its parents shrink to nothing is out of the world until they grow.
                    Err(_)
                        if at.scale.abs() < own.scale.abs()
                            && body.with_shape(collider, own.scale).is_ok() =>
                    {
                        continue;
                    }
                    Err(why) => return Err(refuse(why)),
                };
            }
            if let (Some(was), Some(now)) = (body.on, seat)
                && state.kind() == BodyKind::Kinematic
                && was.parent == now.parent
                && was.onto.rotation != now.onto.rotation
            {
                // Its own velocity and spin go round with what it is attached to.
                let round = now.onto.rotation * was.onto.rotation.inverse();
                state.linear = point(round.rotate(from_point(state.linear)));
                state.angular = point(round.rotate(from_point(state.angular)));
            }
            state.went = None;
            let mut stood = state;
            (stood.position, stood.turn) = (point(at.position), turn_of(at.rotation));
            let left = (stood.position, stood.turn) != (state.position, state.turn);
            match Seat::moved(body.on, seat, left).filter(|_| left) {
                None => stood = state,
                Some(moved) if state.kind() == BodyKind::Kinematic && moved != Moved::Rehung => {
                    let (position, turn) = if moved == Moved::WithParent {
                        stood.coasted(settings)
                    } else {
                        (stood.position, stood.turn)
                    };
                    self.carried.push(Carried {
                        rank,
                        position,
                        turn,
                        linear: state.linear,
                        angular: state.angular,
                    });
                    state.linear = (position - state.position) * (N::ONE / settings.tick);
                    state.angular = turned_in(state.turn, turn, settings.tick);
                    state.went = Some([state.linear, state.angular]);
                }
                Some(moved) => {
                    stood.wake();
                    state = stood;
                    if moved != Moved::WithParent {
                        self.placed.push(rank);
                    }
                }
            }
            if let Some(hung) = hung {
                hung.rank = Some(rank);
                (hung.position, hung.turn) = (stood.position, stood.turn);
            }
            state.apply_force(point(body.acceleration * Num(state.mass())));
            let id = StableId(entity.0);
            if known.is_some() {
                let entry = &mut self.entries[rank];
                entry.id = id;
                entry.body.set_state(state);
                rank += 1;
                continue;
            }
            let shape = body_shape(collider, at.scale).map_err(refuse)?;
            let entry = BodyEntry {
                id,
                body: Body::new(shape, state),
            };
            let shape = (*collider, at.scale, shape_id(collider, at.scale));
            if let Some(slot) = self.shapes.get_mut(rank) {
                *slot = shape;
                self.entries[rank] = entry;
            } else {
                self.shapes.push(shape);
                self.entries.push(entry);
            }
            rank += 1;
        }
        self.shapes.truncate(rank);
        self.entries.truncate(rank);
        Ok(())
    }

    fn run(
        &mut self,
        settings: &Settings,
        contacts: &mut PhysicsContacts3d,
        level: &Level3d<'_>,
        tick: Tick,
    ) -> crate::Result {
        let (fixed, pieces) = level.pieces();
        self.pieces.clear();
        self.pieces.extend(pieces);
        self.materials.clear();
        self.materials.extend(level.feels().map(Feel::material));
        let ground = LevelInput {
            level: fixed,
            layers: u64::MAX,
            friction: GROUND_FRICTION,
            restitution: N::ZERO,
            piece_ids: Some(&self.pieces),
            materials: Some(&self.materials),
        };
        self.events.clear();
        let world = Joined {
            bodies: &mut self.entries,
            joints: &mut self.joints.entries,
            cars: &mut self.cars.entries,
        };
        self.step
            .step_joined(
                tick.number().0,
                settings,
                world,
                Some(ground),
                &mut contacts.contacts,
                &mut self.events,
            )
            .map_err(|error| refusal(error, &self.entries))?;
        contacts.last = self.step.stats();
        #[cfg(feature = "dev")]
        {
            contacts.joints.clear();
            let own = self.joints.entries.iter();
            let own = own.filter(|entry| limb_owner(entry.joint.b) == entry.joint.b);
            contacts.joints.extend(own);
            contacts.cars.clone_from(&self.cars.entries);
            contacts.presses.clear();
            contacts.presses.extend(self.step.presses(settings.tick));
        }
        if let Some(lost) = self
            .entries
            .iter()
            .find(|entry| !entry.body.state().is_finite())
        {
            return Err(refusal(StepError::Body(lost.id), &self.entries));
        }
        for carried in &self.carried {
            let body = &mut self.entries[carried.rank].body;
            body.position = carried.position;
            body.turn = carried.turn;
            body.linear = carried.linear;
            body.angular = carried.angular;
        }
        Ok(())
    }

    /// Give back what the step changed. A body that sleeps is not written.
    fn write(&mut self, bodies: &mut Rows<'_, '_, '_, '_>, family: &Family<'_>) {
        self.moved.clear();
        let mut attached = self.attached.iter().peekable();
        let mut rank = 0;
        for (entity, body, _, _) in bodies.iter() {
            if let Some(hung) = attached.next_if(|hung| hung.entity == entity) {
                rank += usize::from(hung.rank.is_some());
                continue;
            }
            if self.ragdolls.has(entity) {
                continue;
            }
            let changed = body.state != self.entries[rank].body.state()
                || body.shape != self.shapes[rank].2
                || body.acceleration != Vec3::ZERO
                || body.on.is_some();
            if changed {
                self.moved.push(rank);
            }
            rank += 1;
        }
        for &rank in &self.moved {
            let entry = &self.entries[rank];
            let entity = Entity(entry.id.0);
            let (_, body, at, _) = bodies.get_mut(entity).expect("a body the step was given");
            let state = entry.body.state();
            // An upright body and one a rule moved keep the very values the rule wrote.
            if point(at.position) != state.position {
                at.position = from_point(state.position);
            }
            if turn_of(at.rotation) != state.turn {
                at.rotation = rotation_of(state.turn);
            }
            body.state = state;
            body.shape = self.shapes[rank].2;
            body.acceleration = Vec3::ZERO;
            body.on = None;
        }
        self.write_attached(bodies, family);
    }

    /// Give each attached body its place as a transform relative to its parent.
    fn write_attached(&mut self, bodies: &mut Rows<'_, '_, '_, '_>, family: &Family<'_>) {
        let Self {
            attached,
            entries,
            shapes,
            places,
            ..
        } = self;
        let solved = |hung: &Attached| hung.rank.map(|rank| (&entries[rank].body, shapes[rank].2));
        let dynamic = |hung: &Attached| {
            solved(hung).is_some_and(|(body, _)| body.kind() == BodyKind::Dynamic)
        };
        // A kinematic or a fixed body goes on with its parent, wherever the step has taken that,
        // and a kinematic one by its own velocity as well.
        for hung in attached.iter().filter(|hung| !dynamic(hung)) {
            hung.write(solved(hung), bodies, hung.onto);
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
                    hung.write(solved(hung), bodies, onto)
                } else {
                    let own = bodies.get(entity).map(|(_, _, at, _)| *at);
                    let own = own.or_else(|| family.own3d(entity));
                    own.unwrap_or(Transform3d::ORIGIN)
                };
                onto.map_or(own, |onto| onto.compose(own))
            });
        }
    }
}

/// The spin that takes one turn to another in a tick, the short way round.
fn turned_in(from: Turn, to: Turn, dt: N) -> Vector3 {
    let back = Turn {
        x: -from.x,
        y: -from.y,
        z: -from.z,
        ..from
    };
    let mut turn = to.then(back);
    if turn.w < N::ZERO {
        turn = Turn {
            w: -turn.w,
            x: -turn.x,
            y: -turn.y,
            z: -turn.z,
        };
    }
    let axis = Vector3::new(turn.x, turn.y, turn.z);
    let sine = axis.length();
    if sine <= N::ZERO {
        return Vector3::ZERO;
    }
    let half = Angle::of(crate::vec2(Num(turn.w), Num(sine))).turns_now().0;
    axis * (half * N::from_i32(2) * TAU / (sine * dt))
}

fn report(event: &ContactEvent) -> Contact3d {
    let a = whose(event.a);
    let b = match event.partner {
        ContactPartner::Body(b) => Some(whose(b)),
        ContactPartner::LevelPiece(_) => None,
    };
    let normal = from_point(event.normal);
    // The step has a limb after every body, and here whoever it is of keeps the place of its own.
    let (a, b, normal) = match b {
        Some(b) if b < a => (b, Some(a), -normal),
        _ => (a, b, normal),
    };
    Contact3d {
        kind: match event.kind {
            ContactEventKind::Begin => ContactKind::Began,
            ContactEventKind::Pressed => ContactKind::Pressed,
            ContactEventKind::End => ContactKind::Ended,
        },
        a,
        b,
        point: from_point(event.point),
        normal,
        speed: Num(event.speed),
        impulse: Num(event.impulse),
        sensor: event.sensor,
    }
}

/// What to do about a body whose collider has no size where the step finds it.
const RESIZED: &str = "Correct the rule that last wrote the scale of the entity's Transform3d, or of what it is attached to: a body needs one that is finite and not zero.";

/// Say which body the solver refused, and why.
fn refusal(error: StepError, entries: &[BodyEntry]) -> crate::Error {
    let (id, why, remedy) = match error {
        StepError::Body(id) => {
            let body = entries.iter().find(|entry| entry.id == id);
            let state = body.expect("a body the step was given").body.state();
            let why = match state.check() {
                Err(why) => why.to_string(),
                Ok(()) => format!(
                    "its body reaches outside the world, which ends {} m from the origin, from {:?}",
                    thrum_sim3d::DOMAIN_BOUND,
                    from_point(state.position)
                ),
            };
            (Some(whose(id)), why, MOVED)
        }
        StepError::Settings => (
            None,
            String::from(
                "the scene's Physics3d has a gravity that is not a finite number, or a report threshold below zero",
            ),
            SETTINGS,
        ),
        _ => (None, error.to_string(), MOVED),
    };
    refused(STEP3D_NAME, id, &why, remedy)
}
