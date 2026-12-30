//! Bodies that cover more ground in a tick than the gap before them.
//!
//! The sweep knows nothing of a body's spin, which can carry a corner through a thin wall, nor of
//! the speed that a blow gives it in the middle of the tick. So after the solve the way that each
//! body really went is looked at again, and one stops where the middle of a part would go through
//! something. If that something moved, the body is carried along on the side it came from.
use thrum_core::{profile::Number as N, sim::Crew};
use thrum_sim3d::{Shape, Vector3, ray};

use super::{
    constraint::{Constraint, Motion},
    input::{SLOP, SPECULATIVE},
    joints::Apart,
    pairs::Pairs,
    ranks::Ranks,
    seams::Surface,
    touch::{Given, Search, surfaces_along},
};
use crate::BodyEntry;

/// How far the middle of a part goes in a tick before what stands in its way is looked for, as a
/// share of the largest ball that the part holds.
const HEART: N = N::literal(0.25);
/// How deep a body may be sunk in another, as a share of the same ball, before the least way of
/// its middle is looked at. One that is pressed hard goes through a thin wall a little at a time.
const SUNK: N = N::literal(0.5);
/// Most a thing may turn in a tick, in radians, for its turning to count in how it sees a body
/// pass. Seen from a thing that turns further, a straight way bends too much to be taken as one.
const TURNS_SLOWLY: N = N::literal(0.25);
/// Most times the bodies are gone over, since a body that is held can meet another.
const HOLDS: u32 = 4;
/// The middle of a shape and the radius of the largest ball about it that the shape holds.
fn heart(shape: Shape) -> (Vector3, N) {
    match shape {
        Shape::Sphere { center, radius } => (center, radius),
        Shape::Capsule { ends, radius } => ((ends[0] + ends[1]) * N::literal(0.5), radius),
        Shape::Cuboid { center, half_edges } => {
            let [x, y, z] = half_edges.map(Vector3::length);
            (center, x.min(y).min(z))
        }
        Shape::Hull { center, .. } => (center, shape.inner_radius()),
        Shape::Triangle { corners } => (corners[0], N::ZERO),
    }
}

/// Where a body goes in a tick: its centre of mass where the tick starts, and its motion.
#[derive(Clone, Copy)]
struct Way {
    centre: Vector3,
    motion: Motion,
}

impl Way {
    /// Where a point that starts here on the body ends the tick.
    fn carry(&self, start: Vector3) -> Vector3 {
        let (arm, motion) = (start - self.centre, &self.motion);
        if motion.turn == motion.start_turn {
            return start + motion.moved;
        }
        self.centre + motion.moved + motion.turn.rotate(motion.start_turn.unrotate(arm))
    }

    /// Where a point that ends the tick here stood on the body at its start.
    fn trace(&self, end: Vector3) -> Vector3 {
        let motion = &self.motion;
        if motion.turn == motion.start_turn {
            return end - motion.moved;
        }
        let arm = end - self.centre - motion.moved;
        self.centre + motion.start_turn.rotate(motion.turn.unrotate(arm))
    }

    /// The way as others take it, who see a fast spinning thing as one that does not turn.
    fn seen(mut self) -> Self {
        // The distance between two unit turns is half the angle between them.
        let turned = self.motion.turn.distance(self.motion.start_turn) * N::from_i32(2);
        if turned > TURNS_SLOWLY {
            self.motion.turn = self.motion.start_turn;
        }
        self
    }
}

/// What stops a body.
struct Stop {
    /// From where the body would have ended to where it is stopped.
    back: Vector3,
    /// Of the surface that stops it, toward it.
    normal: Vector3,
    /// The speed at which the two part along the normal. Below zero they close.
    parting: N,
}

/// Reusable tests of fast crossings. Each tick refreshes the middle of every part.
#[derive(Default)]
pub(super) struct Hearts {
    /// The middle of each part, by slot, and the radius of the largest ball about it in the part.
    cores: Vec<(Vector3, N)>,
    /// Whether each body, by rank, starts the tick deep in something.
    sunk: Vec<bool>,
    near: Vec<Surface>,
}

impl Hearts {
    pub(super) fn hold(
        &mut self,
        crew: &Crew,
        given: &Given<'_>,
        ranks: &Ranks,
        apart: &Apart,
        pairs: &mut Pairs,
        motions: &mut [Motion],
        contacts: &[Constraint],
    ) {
        self.cores.clear();
        self.cores.extend(
            ranks
                .placement()
                .colliders
                .iter()
                .map(|part| heart(part.shape)),
        );
        self.note_sunk(ranks, contacts);
        let mut crossing = Crossings {
            scratch: self,
            ranks,
            pairs,
            motions,
        };
        crossing.hold(crew, given, apart);
    }

    /// Mark the bodies that start the tick deep in something.
    fn note_sunk(&mut self, ranks: &Ranks, contacts: &[Constraint]) {
        self.sunk.clear();
        self.sunk.resize(ranks.order().len(), false);
        for contact in contacts {
            let separations = contact.points().iter().map(|point| point.separation);
            let depth = -separations.fold(N::ZERO, N::min);
            if depth <= SLOP {
                continue;
            }
            for rank in [contact.ranks.0, contact.ranks.1] {
                if rank < ranks.order().len() {
                    let hearts = &self.cores[ranks.part_range(rank)];
                    self.sunk[rank] |= hearts.iter().any(|&(_, radius)| depth > radius * SUNK);
                }
            }
        }
    }
}

/// Solved motion may be shortened or carried along, but starting geometry stays fixed.
struct Crossings<'a> {
    scratch: &'a mut Hearts,
    ranks: &'a Ranks,
    pairs: &'a mut Pairs,
    motions: &'a mut [Motion],
}

impl Crossings<'_> {
    /// Stop each body where the middle of one of its parts would go through something.
    fn hold(&mut self, crew: &Crew, given: &Given<'_>, apart: &Apart) {
        for _ in 0..HOLDS {
            // A body that was carried along in the last pass may have met others.
            self.pairs
                .find_missed(crew, self.ranks, apart, self.motions, given.bodies);
            self.pairs.order_supports(self.ranks, given.bodies);
            let mut held = false;
            for at in 0..self.pairs.dynamic().len() {
                held |= self.keep_apart(given.bodies, self.pairs.dynamic()[at]);
            }
            for at in 0..self.pairs.supports().len() {
                held |= self.keep_apart(given.bodies, self.pairs.supports()[at]);
            }
            held |= self.hold_at_level(given);
            if !held {
                break;
            }
        }
    }

    /// How far the middle of a part goes before what stands in its way is looked for.
    fn unwatched(&self, slot: usize) -> N {
        if self.scratch.sunk[self.ranks.placement().slot_ranks[slot]] {
            N::ZERO
        } else {
            self.scratch.cores[slot].1 * HEART
        }
    }

    /// Stop the lighter of two bodies if the middle of a part of either went through a part of
    /// the other. Returns whether it did.
    fn keep_apart(&mut self, bodies: &[BodyEntry], (a, b): (usize, usize)) -> bool {
        let ranks = [a, b].map(|slot| self.ranks.placement().slot_ranks[slot]);
        let unwatched = self.unwatched(a).min(self.unwatched(b));
        // `find_missed` has left in the margins how far each body went.
        if self.pairs.margins()[ranks[0]] + self.pairs.margins()[ranks[1]] <= unwatched {
            return false;
        }
        let mass = |rank: usize| self.motions[rank].inverse_mass;
        let (light, heavy) = if mass(ranks[0]) >= mass(ranks[1]) {
            ((a, ranks[0]), (b, ranks[1]))
        } else {
            ((b, ranks[1]), (a, ranks[0]))
        };
        if mass(light.1) == N::ZERO {
            return false;
        }
        let shape = |slot: usize| self.ranks.placement().colliders[slot].shape;
        let ways = [light, heavy].map(|(_, rank)| self.way(bodies, rank));
        let stop = self
            .crossing(light.0, &ways[0], shape(heavy.0), &ways[1].seen())
            .or_else(|| {
                let stop = self.crossing(heavy.0, &ways[1], shape(light.0), &ways[0].seen())?;
                Some(Stop {
                    back: -stop.back,
                    normal: -stop.normal,
                    ..stop
                })
            });
        let Some(stop) = stop else {
            return false;
        };
        self.stop(light.1, heavy.1, &stop);
        true
    }

    fn hold_at_level(&mut self, given: &Given<'_>) -> bool {
        let Some(level) = given.level else {
            return false;
        };
        let still = Way {
            centre: Vector3::ZERO,
            motion: Motion::FIXED,
        };
        let (mut near, mut held) = (std::mem::take(&mut self.scratch.near), false);
        for rank in 0..self.ranks.order().len() {
            if !self.motions[rank].is_pushed() || given.bodies[self.ranks.order()[rank]].body.sensor
            {
                continue;
            }
            for slot in self.ranks.part_range(rank) {
                let (middle, radius) = self.scratch.cores[slot];
                let way = self.way(given.bodies, rank);
                let path = way.carry(middle) - middle;
                if path.length() <= self.unwatched(slot) {
                    continue;
                }
                near.clear();
                let ball = Shape::Sphere {
                    center: middle,
                    radius,
                };
                let search = Search {
                    ends: [path; 2],
                    widen: SPECULATIVE,
                };
                surfaces_along(&level, ball, &search, &mut near);
                for &Surface { shape, .. } in &near {
                    let way = self.way(given.bodies, rank);
                    if let Some(stop) = self.crossing(slot, &way, shape, &still) {
                        self.stop(rank, self.ranks.order().len(), &stop);
                        held = true;
                    }
                }
            }
        }
        self.scratch.near = near;
        held
    }

    /// Where the middle of a part goes through a shape that goes its own way.
    fn crossing(&self, slot: usize, way: &Way, shape: Shape, other: &Way) -> Option<Stop> {
        let (middle, radius) = self.scratch.cores[slot];
        let end = way.carry(middle);
        // The way of the middle as the other sees it, which stands where the tick starts.
        let path = other.trace(end) - middle;
        if path.length() <= self.unwatched(slot) {
            return None;
        }
        let hit = ray(middle, path, shape).ok()??;
        if hit.fraction <= N::ZERO {
            return None;
        }
        let stopped = other.carry(middle + path * hit.fraction + hit.normal * radius);
        let turned = other.motion.start_turn.unrotate(hit.normal);
        let normal = other.motion.turn.rotate(turned);
        let arm = stopped - other.centre - other.motion.moved;
        let parting = way.motion.linear - other.motion.point_velocity(arm);
        Some(Stop {
            back: stopped - end,
            normal,
            parting: parting.dot(normal),
        })
    }

    /// Put a body back to where another stopped it, and take the speed at which the two close.
    fn stop(&mut self, light: usize, heavy: usize, stop: &Stop) {
        let shares = [light, heavy].map(|rank| self.motions[rank].inverse_mass);
        let push = stop.normal * (stop.parting.min(N::ZERO) / (shares[0] + shares[1]));
        let body = &mut self.motions[light];
        body.moved = body.moved + stop.back;
        self.pairs.lengthen(light, stop.back.length());
        body.linear = body.linear - push * shares[0];
        let other = &mut self.motions[heavy];
        other.linear = other.linear + push * shares[1];
    }

    fn way(&self, bodies: &[BodyEntry], rank: usize) -> Way {
        Way {
            centre: bodies[self.ranks.order()[rank]].body.centre(),
            motion: self.motions[rank],
        }
    }
}
