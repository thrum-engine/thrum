//! A soft-constraint solver with sub-steps, after Box2D 3's soft step.
//!
//! Each tick solves pairs in the order of the two bodies' stable identities. Each sub-step advances
//! velocities, applies the impulses each contact point held last time, solves each
//! contact once as a soft constraint, advances positions and relaxes. Bounce is applied
//! at the end of the tick.
use super::collide::{Manifold, collide};
use super::contacts::{ContactEvent, ContactEventKind, Contacts, KeptPoint, Pair};
use super::math::Rotation;
use super::math::{add, cross, dot, half, scale, spin, sub, vector};
use super::state::{Body, BodyEntry, BodyKind, Settings};

use thrum_core::{
    StableId,
    profile::{Number as N, Vector},
};

/// Overlap a resting contact is allowed.
const SLOP: N = N::literal(0.005);
/// Gap within which a pair keeps contact points before either moves.
pub(super) const SPECULATIVE: N = N::literal(0.02);
/// Stiffness of a contact between two moving bodies, capped at a quarter of the sub-step rate.
const CONTACT_HERTZ: N = N::literal(60.0);
/// Damping ratio of a contact.
const DAMPING_RATIO: N = N::literal(20.0);
/// Fastest an overlap is pushed apart, in units a second.
const PUSH_OUT: N = N::literal(3.0);
/// Below this speed of approach a pair does not bounce.
const RESTITUTION_THRESHOLD: N = N::ONE;

#[derive(Clone, Copy, Debug)]
struct Soft {
    bias_rate: N,
    mass_scale: N,
    impulse_scale: N,
}

impl Soft {
    fn new(hertz: N, ratio: N, h: N) -> Self {
        let omega = N::from_i32(2) * N::literal(std::f32::consts::PI) * hertz;
        let a1 = N::from_i32(2) * ratio + h * omega;
        let a2 = h * omega * a1;
        let a3 = N::ONE / (N::ONE + a2);
        Self {
            bias_rate: omega / a1,
            mass_scale: a2 * a3,
            impulse_scale: a3,
        }
    }
}

/// A body's solver state for one tick, held by rank in identity order.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Motion {
    pub(super) linear: Vector,
    pub(super) angular: N,
    pub(super) moved: Vector,
    pub(super) turned: Rotation,
    pub(super) inverse_mass: N,
    inverse_inertia: N,
    /// How fast the moving floor under it goes, for a body that its floor takes along. Damping slows
    /// it toward this.
    pub(super) floor: Vector,
}

impl Motion {
    /// Go on for a sub-step at the velocities it has.
    fn advance(&mut self, h: N) {
        self.moved = add(self.moved, scale(self.linear, h));
        self.turned = self.turned.advance(h * self.angular);
    }
}

impl Body {
    /// Where a tick takes a body that nothing pushes, at the velocities it has. A kinematic body
    /// ends a step here to the bit.
    pub fn coasted(&self, settings: &Settings) -> (Vector, Rotation) {
        let mut motion = Motion {
            linear: self.linear,
            angular: self.angular,
            ..Motion::default()
        };
        let h = settings.substep();
        for _ in 0..settings.substeps {
            motion.advance(h);
        }
        (
            add(self.position, motion.moved),
            self.rotation.then(motion.turned),
        )
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Point {
    anchor_a: Vector,
    anchor_b: Vector,
    base_separation: N,
    separation: N,
    normal_mass: N,
    tangent_mass: N,
    normal_impulse: N,
    tangent_impulse: N,
    max_normal_impulse: N,
    relative_velocity: N,
    lift: N,
    total_impulse: N,
    feature: u32,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Constraint {
    pub(super) a: usize,
    pub(super) b: usize,
    pub(super) normal: Vector,
    pub(super) centre: Vector,
    pub(super) friction: N,
    restitution: N,
    /// What to add to the speed at which its sides slide, along the tangent, for a moving floor that
    /// has yet to give a part of its speed to the body on it.
    held_back: N,
    soft: Soft,
    count: usize,
    points: [Point; 2],
}

impl Constraint {
    /// How hard its points press for a sub-step.
    pub(super) fn load(&self) -> N {
        let points = self.points[..self.count].iter();
        points.fold(N::ZERO, |sum, point| sum + point.normal_impulse)
    }

    /// Let the floor under this body rub on it as if it went slower by so much.
    pub(super) fn hold_back(&mut self, rank: usize, by: Vector) {
        if by != Vector::default() {
            let by = dot(by, tangent(self.normal));
            self.held_back = if self.a == rank { -by } else { by };
        }
    }

    /// Whether its bodies pressed each other in the tick.
    pub(super) fn pushed(&self) -> bool {
        let mut points = self.points[..self.count].iter();
        points.any(|point| point.total_impulse > N::ZERO)
    }

    /// How hard they did, over the tick.
    pub(super) fn pressed(&self) -> N {
        let points = self.points[..self.count].iter();
        points.fold(N::ZERO, |sum, point| sum + point.total_impulse)
    }
}

/// What the last step did, for tests, witnesses and costs. Not world state.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct StepStats {
    /// Dynamic bodies the step moved.
    pub awake: usize,
    /// Dynamic bodies that slept through it.
    pub asleep: usize,
    /// Contacts the solver solved.
    pub solved: usize,
    /// Bodies that fell asleep at its end.
    pub slept: usize,
    /// The deepest overlap of any solved contact at the end of the step, in units.
    pub deepest: N,
    /// Sleeping bodies it woke.
    pub woke: usize,
}

fn apply(motion: &mut [Motion], (ra, rb): (usize, usize), point: &Point, impulse: Vector) {
    let a = &mut motion[ra];
    a.linear = sub(a.linear, scale(impulse, a.inverse_mass));
    a.angular = a.angular - a.inverse_inertia * cross(point.anchor_a, impulse);
    let b = &mut motion[rb];
    b.linear = add(b.linear, scale(impulse, b.inverse_mass));
    b.angular = b.angular + b.inverse_inertia * cross(point.anchor_b, impulse);
}

fn relative(motion: &[Motion], (ra, rb): (usize, usize), point: &Point) -> Vector {
    let a = &motion[ra];
    let b = &motion[rb];
    sub(
        add(b.linear, spin(b.angular, point.anchor_b)),
        add(a.linear, spin(a.angular, point.anchor_a)),
    )
}

/// A contact point's separation after the bodies have moved and turned by `a` and `b`.
fn separation(a: &Motion, b: &Motion, normal: Vector, point: &Point) -> N {
    let d = add(
        sub(b.moved, a.moved),
        sub(
            b.turned.rotate(point.anchor_b),
            a.turned.rotate(point.anchor_a),
        ),
    );
    dot(d, normal) + point.base_separation
}

fn tangent(normal: Vector) -> Vector {
    vector(normal.y, -normal.x)
}

/// Bodies in stable identity order, with this tick's wake decisions already made.
pub(super) struct Ranked<'a> {
    pub(super) bodies: &'a [BodyEntry],
    pub(super) order: &'a [usize],
    pub(super) active: &'a [bool],
}

/// A tick's motion and contact work. Pair storage trades places with the history at commit.
#[derive(Default)]
pub(super) struct Solver {
    motions: Vec<Motion>,
    constraints: Vec<Constraint>,
    pairs: Vec<Pair>,
}

impl Solver {
    pub(super) fn motions(&self) -> &[Motion] {
        &self.motions
    }

    pub(super) fn constraints(&self) -> &[Constraint] {
        &self.constraints
    }

    /// The floor can lend velocity and change friction before the first sub-step.
    pub(super) fn before_solve(&mut self) -> (&mut [Motion], &mut [Constraint]) {
        (&mut self.motions, &mut self.constraints)
    }

    pub(super) fn prepare(
        &mut self,
        settings: &Settings,
        ranked: &Ranked<'_>,
        candidates: &[(usize, usize)],
        margins: &[N],
        contacts: &Contacts,
    ) {
        let Ranked {
            bodies,
            order,
            active,
        } = *ranked;
        let substeps = N::from_i32(i32::try_from(settings.substeps).expect("bounded substeps"));
        let h = settings.substep();
        let hertz = CONTACT_HERTZ.min(substeps / settings.tick / N::from_i32(4));
        let moving_soft = Soft::new(hertz, DAMPING_RATIO, h);
        let fixed_soft = Soft::new(hertz * N::from_i32(2), DAMPING_RATIO, h);
        self.motions.clear();
        for (rank, &index) in order.iter().enumerate() {
            let body = &bodies[index].body;
            let still = !active[rank];
            self.motions.push(Motion {
                linear: if still {
                    Vector::default()
                } else {
                    body.linear
                },
                angular: if still { N::ZERO } else { body.angular },
                moved: Vector::default(),
                turned: Rotation::IDENTITY,
                inverse_mass: body.inverse_mass(),
                inverse_inertia: body.inverse_inertia(),
                floor: Vector::default(),
            });
        }
        self.constraints.clear();
        let mut cursor = 0;
        for &(rank_a, rank_b) in candidates {
            let entry_a = &bodies[order[rank_a]];
            let entry_b = &bodies[order[rank_b]];
            if entry_a.body.is_asleep() || entry_b.body.is_asleep() {
                continue;
            }
            let margin = SPECULATIVE + margins[rank_a] + margins[rank_b];
            let manifold: Manifold = collide(&entry_a.body, &entry_b.body, margin);
            if manifold.count == 0 {
                continue;
            }
            let key = (entry_a.id, entry_b.id);
            while cursor < contacts.pairs.len()
                && (contacts.pairs[cursor].a, contacts.pairs[cursor].b) < key
            {
                cursor += 1;
            }
            let kept: &[KeptPoint] = contacts
                .pairs
                .get(cursor)
                .filter(|pair| (pair.a, pair.b) == key)
                .map_or(&[], Pair::kept);
            let (ma, ia) = (
                self.motions[rank_a].inverse_mass,
                self.motions[rank_a].inverse_inertia,
            );
            let (mb, ib) = (
                self.motions[rank_b].inverse_mass,
                self.motions[rank_b].inverse_inertia,
            );
            let normal = manifold.normal;
            let fall = |entry: &BodyEntry| {
                if entry.body.kind() == BodyKind::Dynamic {
                    scale(settings.gravity, entry.body.gravity_scale)
                } else {
                    Vector::default()
                }
            };
            let (fall_a, fall_b) = (fall(entry_a), fall(entry_b));
            let mut constraint = Constraint {
                a: rank_a,
                b: rank_b,
                normal,
                centre: Vector::default(),
                friction: (entry_a.body.friction * entry_b.body.friction).sqrt(),
                restitution: entry_a.body.restitution.max(entry_b.body.restitution),
                held_back: N::ZERO,
                soft: if ma == N::ZERO || mb == N::ZERO {
                    fixed_soft
                } else {
                    moving_soft
                },
                count: manifold.count,
                points: [Point::default(); 2],
            };
            let mut centre = Vector::default();
            for (slot, found) in manifold.points[..manifold.count].iter().enumerate() {
                let anchor_a = sub(found.point, entry_a.body.position);
                let anchor_b = sub(found.point, entry_b.body.position);
                let rna = cross(anchor_a, normal);
                let rnb = cross(anchor_b, normal);
                let along = mb + ma + ia * rna * rna + ib * rnb * rnb;
                let t = tangent(normal);
                let rta = cross(anchor_a, t);
                let rtb = cross(anchor_b, t);
                let across = ma + mb + ia * rta * rta + ib * rtb * rtb;
                let carried = kept.iter().find(|point| point.feature == found.feature);
                let mut point = Point {
                    anchor_a,
                    anchor_b,
                    base_separation: found.separation - dot(sub(anchor_b, anchor_a), normal),
                    separation: found.separation,
                    normal_mass: if along > N::ZERO {
                        N::ONE / along
                    } else {
                        N::ZERO
                    },
                    tangent_mass: if across > N::ZERO {
                        N::ONE / across
                    } else {
                        N::ZERO
                    },
                    normal_impulse: carried.map_or(N::ZERO, |p| p.normal_impulse),
                    tangent_impulse: carried.map_or(N::ZERO, |p| p.tangent_impulse),
                    feature: found.feature,
                    ..Point::default()
                };
                // The speed the pair will meet at: the speed of approach at the start of the
                // tick, quickened by gravity across the gap. Bounce keeps this speed, so a
                // ball that is stopped at the surface mid-tick loses none of its fall.
                let approach = dot(normal, relative(&self.motions, (rank_a, rank_b), &point));
                let pull = dot(sub(fall_a, fall_b), normal);
                point.relative_velocity =
                    if approach < N::ZERO && pull > N::ZERO && found.separation > N::ZERO {
                        -(approach * approach + N::from_i32(2) * pull * found.separation).sqrt()
                    } else {
                        approach
                    };
                // A sub-step advances velocity before position, so a body leaving the
                // surface loses one sub-step of the pull before it moves. A bounce gives
                // it back, so a bounce of 1 keeps its height.
                point.lift = pull.max(N::ZERO) * h;
                constraint.points[slot] = point;
                centre = add(centre, found.point);
            }
            constraint.centre = if manifold.count == 2 {
                scale(centre, half())
            } else {
                centre
            };
            self.constraints.push(constraint);
        }
    }

    pub(super) fn solve(
        &mut self,
        settings: &Settings,
        ranked: &Ranked<'_>,
        stats: &mut StepStats,
    ) {
        let Ranked {
            bodies,
            order,
            active,
        } = *ranked;
        let substeps = N::from_i32(i32::try_from(settings.substeps).expect("bounded substeps"));
        let h = settings.substep();
        let inverse_h = substeps / settings.tick;
        let gravity = settings.gravity;
        stats.solved = self
            .constraints
            .iter()
            .map(|constraint| constraint.count)
            .sum();
        for substep in 0..settings.substeps {
            for (rank, &index) in order.iter().enumerate() {
                let body = &bodies[index].body;
                if body.kind() != BodyKind::Dynamic || !active[rank] {
                    continue;
                }
                let motion = &mut self.motions[rank];
                let linear_damping = N::ONE / (N::ONE + h * body.linear_damping);
                let angular_damping = N::ONE / (N::ONE + h * body.angular_damping);
                let mut push = add(
                    scale(body.force, motion.inverse_mass),
                    scale(gravity, body.gravity_scale),
                );
                let acceleration = bodies[index].acceleration;
                if acceleration != Vector::default() {
                    push = add(push, acceleration);
                }
                let slowed = if motion.floor == Vector::default() {
                    scale(motion.linear, linear_damping)
                } else {
                    let own = sub(motion.linear, motion.floor);
                    add(scale(own, linear_damping), motion.floor)
                };
                motion.linear = add(slowed, scale(push, h));
                motion.angular =
                    motion.angular * angular_damping + h * motion.inverse_inertia * body.torque;
            }
            for c in &self.constraints {
                let t = tangent(c.normal);
                for point in &c.points[..c.count] {
                    let impulse = add(
                        scale(c.normal, point.normal_impulse),
                        scale(t, point.tangent_impulse),
                    );
                    apply(&mut self.motions, (c.a, c.b), point, impulse);
                }
            }
            self.solve_contacts(inverse_h, true, substep % 2 == 1);
            for rank in 0..order.len() {
                if !active[rank] {
                    continue;
                }
                self.motions[rank].advance(h);
            }
            self.solve_contacts(inverse_h, false, substep % 2 == 1);
            for c in &mut self.constraints {
                for point in &mut c.points[..c.count] {
                    point.total_impulse = point.total_impulse + point.normal_impulse;
                }
            }
        }
        self.restitution();
    }

    /// Solve each contact once. `turn` alternates the order of a pair's two points from
    /// one sub-step to the next, so a box on two points does not lean toward the first.
    fn solve_contacts(&mut self, inverse_h: N, bias: bool, turn: bool) {
        let motions = &mut self.motions;
        for c in &mut self.constraints {
            let (a, b) = (motions[c.a], motions[c.b]);
            let order: [usize; 2] = if turn && c.count == 2 { [1, 0] } else { [0, 1] };
            for &slot in &order[..c.count] {
                let point = &mut c.points[slot];
                let separation = separation(&a, &b, c.normal, point);
                let (velocity_bias, mass_scale, impulse_scale) = if separation > N::ZERO {
                    (separation * inverse_h, N::ONE, N::ZERO)
                } else if bias {
                    (
                        (c.soft.bias_rate * separation).max(-PUSH_OUT),
                        c.soft.mass_scale,
                        c.soft.impulse_scale,
                    )
                } else {
                    (N::ZERO, N::ONE, N::ZERO)
                };
                let speed = dot(relative(motions, (c.a, c.b), point), c.normal);
                let change = -(point.normal_mass * mass_scale * (speed + velocity_bias))
                    - impulse_scale * point.normal_impulse;
                let total = (point.normal_impulse + change).max(N::ZERO);
                let applied = total - point.normal_impulse;
                point.normal_impulse = total;
                point.max_normal_impulse = point.max_normal_impulse.max(applied);
                apply(motions, (c.a, c.b), point, scale(c.normal, applied));
            }
            let t = tangent(c.normal);
            for &slot in &order[..c.count] {
                let point = &mut c.points[slot];
                let mut speed = dot(relative(motions, (c.a, c.b), point), t);
                if c.held_back != N::ZERO {
                    speed = speed + c.held_back;
                }
                let limit = c.friction * point.normal_impulse;
                let total =
                    (point.tangent_impulse - point.tangent_mass * speed).clamp(-limit, limit);
                let applied = total - point.tangent_impulse;
                point.tangent_impulse = total;
                apply(motions, (c.a, c.b), point, scale(t, applied));
            }
        }
    }

    fn restitution(&mut self) {
        let motions = &mut self.motions;
        for c in &mut self.constraints {
            if c.restitution == N::ZERO {
                continue;
            }
            for point in &mut c.points[..c.count] {
                if point.relative_velocity > -RESTITUTION_THRESHOLD
                    || point.max_normal_impulse == N::ZERO
                {
                    continue;
                }
                let speed = dot(relative(motions, (c.a, c.b), point), c.normal);
                let change = -(point.normal_mass
                    * (speed + c.restitution * point.relative_velocity - point.lift));
                let total = (point.normal_impulse + change).max(N::ZERO);
                let applied = total - point.normal_impulse;
                point.normal_impulse = total;
                point.max_normal_impulse = point.max_normal_impulse.max(applied);
                point.total_impulse = point.total_impulse + applied;
                apply(motions, (c.a, c.b), point, scale(c.normal, applied));
            }
        }
    }

    pub(super) fn report(
        &mut self,
        settings: &Settings,
        ranked: &Ranked<'_>,
        ids: &[StableId],
        contacts: &mut Contacts,
        stats: &mut StepStats,
        events: &mut Vec<ContactEvent>,
    ) {
        self.pairs.clear();
        let mut old = contacts.pairs.iter().peekable();
        // A pair neither of whose bodies moves this tick is kept as it was.
        let mut kept_pairs = std::mem::take(&mut self.pairs);
        let Ranked {
            bodies,
            order,
            active,
        } = *ranked;
        let dormant = |pair: &Pair| {
            let rank = |id| ids.binary_search(&id).ok();
            match (rank(pair.a), rank(pair.b)) {
                (Some(a), Some(b)) => !active[a] && !active[b],
                _ => false,
            }
        };
        let end = |pair: &Pair, events: &mut Vec<ContactEvent>, kept: &mut Vec<Pair>| {
            if dormant(pair) {
                kept.push(*pair);
                return;
            }
            if pair.touching {
                events.push(ContactEvent {
                    kind: ContactEventKind::End,
                    a: pair.a,
                    b: pair.b,
                    point: pair.centre,
                    normal: pair.normal,
                    speed: N::ZERO,
                    impulse: N::ZERO,
                });
            }
        };
        for c in &self.constraints {
            let a = bodies[order[c.a]].id;
            let b = bodies[order[c.b]].id;
            let mut was = false;
            while let Some(pair) = old.next_if(|pair| (pair.a, pair.b) <= (a, b)) {
                if (pair.a, pair.b) == (a, b) {
                    was = pair.touching;
                } else {
                    end(pair, events, &mut kept_pairs);
                }
            }
            let points = &c.points[..c.count];
            for point in points {
                let overlap = -separation(&self.motions[c.a], &self.motions[c.b], c.normal, point);
                stats.deepest = stats.deepest.max(overlap);
            }
            let impulse = points
                .iter()
                .fold(N::ZERO, |sum, point| sum + point.total_impulse);
            let closest = points
                .iter()
                .fold(points[0].separation, |low, point| low.min(point.separation));
            let touching = impulse > N::ZERO || closest <= SLOP;
            let event = |kind| ContactEvent {
                kind,
                a,
                b,
                point: c.centre,
                normal: c.normal,
                speed: points
                    .iter()
                    .fold(N::ZERO, |fast, point| fast.max(-point.relative_velocity)),
                impulse,
            };
            if touching && !was {
                events.push(event(ContactEventKind::Begin));
            }
            if touching && impulse > settings.report_threshold {
                events.push(event(ContactEventKind::Pressed));
            }
            if was && !touching {
                events.push(event(ContactEventKind::End));
            }
            let mut kept = [KeptPoint::default(); 2];
            for (slot, point) in points.iter().enumerate() {
                kept[slot] = KeptPoint {
                    feature: point.feature,
                    normal_impulse: point.normal_impulse,
                    tangent_impulse: point.tangent_impulse,
                };
            }
            kept_pairs.push(Pair {
                a,
                b,
                touching,
                centre: if contacts.supports.is_some() {
                    c.centre
                } else {
                    Vector::default()
                },
                normal: if contacts.supports.is_some() {
                    c.normal
                } else {
                    Vector::default()
                },
                count: u8::try_from(c.count).expect("two points"),
                points: kept,
            });
        }
        for pair in old {
            end(pair, events, &mut kept_pairs);
        }
        self.pairs = kept_pairs;
        std::mem::swap(&mut contacts.pairs, &mut self.pairs);
    }
}
