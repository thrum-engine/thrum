//! Advance one tick in stable identity order. The step owns the index and island work, and
//! brings the floor and contact solver together after the wake decisions.
use super::collide::collide;
use super::contacts::{ContactEvent, Contacts};
use super::fixed::FixedBodies;
use super::floor::Floors;
use super::math::{add, half, length};
use super::solver::{Ranked, SPECULATIVE, Solver, StepStats};
use super::state::{BodyEntry, BodyKind, Settings};
use crate::{Circle, CircleIndex};
use thrum_core::{
    StableId,
    profile::{Number as N, StateEncode, Vector},
};

/// A body slower than this, in units a second at its rim, counts as still.
const SLEEP_SPEED: N = N::literal(0.05);
/// An island whose every body has been still this many seconds sleeps.
const TIME_TO_SLEEP: N = N::literal(0.5);

/// A step refused before it changed anything.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StepError {
    /// Two bodies share a stable identity.
    Duplicate(StableId),
    /// A body is not finite or is outside the index's domain.
    Body(StableId),
    /// The tick, sub-steps, gravity, threshold or cell size is invalid.
    Settings,
}

impl std::fmt::Display for StepError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for StepError {}

/// Reusable work for [`BodyStep::step`]. Holds nothing a later tick depends on.
pub struct BodyStep {
    order: Vec<usize>,
    ids: Vec<StableId>,
    /// Whether each body, by rank, moves this tick and so looks for pairs.
    active: Vec<bool>,
    /// Island parents, by rank.
    parents: Vec<usize>,
    /// Least time still in each island, by root rank.
    least: Vec<N>,
    stats: StepStats,
    circles: Vec<Circle>,
    margins: Vec<N>,
    index: Option<(N, CircleIndex)>,
    candidates: Vec<(usize, usize)>,
    solver: Solver,
    floors: Floors,
}

impl Default for BodyStep {
    fn default() -> Self {
        Self::new()
    }
}

fn root(parents: &mut [usize], mut rank: usize) -> usize {
    while parents[rank] != rank {
        let parent = parents[rank];
        parents[rank] = parents[parent];
        rank = parent;
    }
    rank
}

/// Join two islands. The lesser rank is the root, so islands do not depend on the order
/// of joins.
fn join(parents: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root(parents, a), root(parents, b));
    if a != b {
        parents[a.max(b)] = a.min(b);
    }
}

impl BodyStep {
    /// Empty work buffers; they grow to the largest world stepped.
    pub fn new() -> Self {
        Self {
            order: Vec::new(),
            ids: Vec::new(),
            active: Vec::new(),
            parents: Vec::new(),
            least: Vec::new(),
            stats: StepStats::default(),
            circles: Vec::new(),
            margins: Vec::new(),
            index: None,
            candidates: Vec::new(),
            solver: Solver::default(),
            floors: Floors::default(),
        }
    }

    /// [`step`](Self::step) among bodies that stay. The result is what it would be with them at
    /// the end of `bodies`, and `bodies` is left without them unless the step was refused.
    ///
    /// # Errors
    /// As [`step`](Self::step).
    ///
    /// # Panics
    /// As [`step`](Self::step).
    pub fn step_among(
        &mut self,
        settings: &Settings,
        bodies: &mut Vec<BodyEntry>,
        fixed: &mut FixedBodies,
        contacts: &mut Contacts,
        events: &mut Vec<ContactEvent>,
    ) -> Result<(), StepError> {
        let own = bodies.len();
        fixed.join(settings, bodies, contacts);
        self.step(settings, bodies, contacts, events)?;
        bodies.truncate(own);
        // The step wrote down those that it had.
        if let Some(supports) = &mut contacts.supports
            && let Some(first) = fixed.ids().first()
        {
            supports.truncate(supports.partition_point(|id| id < first));
            supports.extend_from_slice(fixed.ids());
        }
        Ok(())
    }
    /// Advance every body one tick, keep each pair's contact in `contacts`, and append
    /// the tick's contact events to `events` in the pairs' fixed order.
    ///
    /// Bodies may come in any order: the step orders them by stable identity, so the
    /// result for each body does not depend on it. Forces and torques are cleared.
    /// A world with no body and no contact does no work.
    ///
    /// # Errors
    /// Invalid settings, a repeated identity, or a body that is not finite or is outside
    /// the index's domain. Nothing is changed on refusal.
    ///
    /// # Panics
    /// More than `u32::MAX` bodies.
    pub fn step(
        &mut self,
        settings: &Settings,
        bodies: &mut [BodyEntry],
        contacts: &mut Contacts,
        events: &mut Vec<ContactEvent>,
    ) -> Result<(), StepError> {
        if bodies.is_empty() && contacts.pairs.is_empty() {
            return Ok(());
        }
        let valid = settings.tick.is_finite()
            && settings.tick > N::ZERO
            && settings.substeps > 0
            && settings.substeps <= 64
            && settings.gravity.is_finite()
            && settings.report_threshold.is_finite();
        if !valid {
            return Err(StepError::Settings);
        }
        if self
            .index
            .as_ref()
            .is_none_or(|(cell, _)| *cell != settings.cell)
        {
            let index = CircleIndex::new(settings.cell).map_err(|_| StepError::Settings)?;
            self.index = Some((settings.cell, index));
        }
        self.order.clear();
        self.order.extend(0..bodies.len());
        self.order.sort_unstable_by_key(|&index| bodies[index].id);
        for pair in self.order.windows(2) {
            if bodies[pair[0]].id == bodies[pair[1]].id {
                return Err(StepError::Duplicate(bodies[pair[0]].id));
            }
        }
        for &index in &self.order {
            if !bodies[index].body.is_finite() {
                return Err(StepError::Body(bodies[index].id));
            }
        }
        self.stats = StepStats::default();
        self.ids.clear();
        self.ids
            .extend(self.order.iter().map(|&index| bodies[index].id));
        self.wake(bodies, contacts);
        let dt = settings.tick;
        self.circles.clear();
        self.margins.clear();
        for (rank, &index) in self.order.iter().enumerate() {
            let body = &bodies[index].body;
            let bound = body.shape_ref().bound();
            let travel = if self.active[rank] {
                (length(body.linear) + body.angular.abs() * bound) * dt
            } else {
                N::ZERO
            };
            self.margins.push(travel);
            self.circles.push(Circle {
                slot: u32::try_from(rank).expect("body count fits u32"),
                centre: body.position,
                radius: bound + travel + SPECULATIVE * half(),
            });
        }
        self.candidates.clear();
        if self.active.contains(&true) {
            let (_, index) = self.index.as_mut().expect("index made above");
            index.build(&self.circles).map_err(|error| match error {
                crate::QueryError::Body(slot) => {
                    StepError::Body(bodies[self.order[slot as usize]].id)
                }
                _ => StepError::Settings,
            })?;
            if bodies.iter().any(|entry| entry.body.is_asleep()) {
                self.wake_touched(bodies);
            }
            self.find_pairs(bodies);
        }
        let ranked = Ranked {
            bodies,
            order: &self.order,
            active: &self.active,
        };
        self.solver
            .prepare(settings, &ranked, &self.candidates, &self.margins, contacts);
        self.floors.ride(settings, &ranked, &mut self.solver);
        self.solver.solve(settings, &ranked, &mut self.stats);
        self.floors.hold_carried(&ranked, &self.solver);
        self.solver.report(
            settings,
            &ranked,
            &self.ids,
            contacts,
            &mut self.stats,
            events,
        );
        for (rank, &index) in self.order.iter().enumerate() {
            let body = &mut bodies[index].body;
            let motion = &self.solver.motions()[rank];
            if self.active[rank] {
                body.position = add(body.position, motion.moved);
                // An upright body keeps its turn bit for bit: no renormalisation drifts it.
                if !body.is_upright() {
                    body.rotation = body.rotation.then(motion.turned);
                }
                body.linear = motion.linear;
                if body.kind() == BodyKind::Dynamic {
                    body.rides = self.floors.rides(rank, self.solver.constraints());
                }
                body.angular = if body.is_upright() {
                    N::ZERO
                } else {
                    motion.angular
                };
            }
            body.force = Vector::default();
            body.torque = N::ZERO;
        }
        self.sleep(settings, bodies, contacts);
        if let Some(ids) = &mut contacts.supports {
            ids.clear();
            ids.extend(
                self.order
                    .iter()
                    .map(|&i| &bodies[i])
                    .filter(|entry| entry.body.kind() != BodyKind::Dynamic)
                    .map(|entry| entry.id),
            );
        }
        Ok(())
    }

    /// What the last step did.
    pub fn stats(&self) -> StepStats {
        self.stats
    }

    fn root(&mut self, rank: usize) -> usize {
        root(&mut self.parents, rank)
    }

    /// Mark which bodies move this tick. A sleeping island wakes whole when a rule stirs
    /// one of its bodies or a body one of them touched is gone.
    fn wake(&mut self, bodies: &mut [BodyEntry], contacts: &Contacts) {
        let count = self.order.len();
        self.parents.clear();
        self.parents.extend(0..count);
        self.active.clear();
        let mut sleepers = false;
        for &index in &self.order {
            let body = &bodies[index].body;
            let moving = match body.kind() {
                BodyKind::Static => false,
                BodyKind::Kinematic => body.linear != Vector::default() || body.angular != N::ZERO,
                BodyKind::Dynamic => !body.is_asleep(),
            };
            sleepers |= body.is_asleep();
            let added = body.kind() != BodyKind::Dynamic
                && contacts
                    .supports
                    .as_ref()
                    .is_some_and(|ids| ids.binary_search(&bodies[index].id).is_err());
            self.active.push(moving || added);
        }
        if !sleepers {
            return;
        }
        // Sleeping islands, from the pairs they kept: every pair two sleeping bodies keep
        // had contact points when they fell asleep.
        let order = &self.order;
        let sleeping = |rank: usize| bodies[order[rank]].body.is_asleep();
        let mut stirred = Vec::new();
        for pair in &contacts.pairs {
            let ids = &self.ids;
            let rank = |id| ids.binary_search(&id).ok();
            match (rank(pair.a), rank(pair.b)) {
                (Some(a), Some(b)) => {
                    if sleeping(a) && sleeping(b) {
                        join(&mut self.parents, a, b);
                    } else if sleeping(a) && self.active[b] {
                        stirred.push(a);
                    } else if sleeping(b) && self.active[a] {
                        stirred.push(b);
                    }
                }
                (Some(left), None) | (None, Some(left)) => {
                    if sleeping(left) {
                        stirred.push(left);
                    }
                }
                (None, None) => {}
            }
        }
        for (rank, &index) in self.order.iter().enumerate() {
            if bodies[index].body.is_asleep() && bodies[index].body.stirred() {
                stirred.push(rank);
            }
        }
        self.wake_islands(bodies, &stirred);
    }

    /// Wake every sleeping body in the islands of `ranks`.
    fn wake_islands(&mut self, bodies: &mut [BodyEntry], ranks: &[usize]) {
        if ranks.is_empty() {
            return;
        }
        let mut roots: Vec<usize> = ranks.iter().map(|&rank| self.root(rank)).collect();
        roots.sort_unstable();
        roots.dedup();
        for rank in 0..self.order.len() {
            let body = &mut bodies[self.order[rank]].body;
            if !body.is_asleep() {
                continue;
            }
            let root = self.root(rank);
            if roots.binary_search(&root).is_ok() {
                let body = &mut bodies[self.order[rank]].body;
                body.wake();
                self.active[rank] = true;
                self.stats.woke += 1;
            }
        }
    }

    /// Wake each sleeping island a moving body reaches this tick.
    fn wake_touched(&mut self, bodies: &mut [BodyEntry]) {
        let (_, index) = self.index.as_ref().expect("index built");
        let mut touched = Vec::new();
        for rank in 0..self.order.len() {
            if !self.active[rank] {
                continue;
            }
            let body = &bodies[self.order[rank]].body;
            let circle = self.circles[rank];
            let order = &self.order;
            let margins = &self.margins;
            index
                .overlap(circle.centre, circle.radius, |other| {
                    let other_rank = other.slot as usize;
                    let other_body = &bodies[order[other_rank]].body;
                    if other_body.is_asleep() {
                        let margin = SPECULATIVE + margins[rank] + margins[other_rank];
                        if collide(body, other_body, margin).count > 0 {
                            touched.push(other_rank);
                        }
                    }
                })
                .expect("validated circles");
        }
        self.wake_islands(bodies, &touched);
    }

    /// Count each awake body's time still, and put to sleep each island whose every body
    /// has been still long enough. Islands join dynamic bodies through touching pairs.
    fn sleep(&mut self, settings: &Settings, bodies: &mut [BodyEntry], contacts: &Contacts) {
        let count = self.order.len();
        self.parents.clear();
        self.parents.extend(0..count);
        let dt = settings.tick;
        let mut awake = 0;
        for (rank, &index) in self.order.iter().enumerate() {
            let body = &mut bodies[index].body;
            if body.kind() != BodyKind::Dynamic {
                continue;
            }
            if body.is_asleep() {
                self.stats.asleep += 1;
                continue;
            }
            awake += 1;
            let bound = body.shape_ref().bound();
            let motion = &self.solver.motions()[rank];
            let speed = length(body.linear) + bound * body.angular.abs();
            let shift = (length(motion.moved) + bound * motion.turned.sin.abs()) / dt * half();
            let still = speed.max(shift) < SLEEP_SPEED;
            body.set_still_for(if still {
                (body.still_for() + dt).min(TIME_TO_SLEEP)
            } else {
                N::ZERO
            });
        }
        self.stats.awake = awake;
        if awake == 0 {
            return;
        }
        // A pair with contact points, touching or about to, joins two dynamic bodies into one
        // island, as Box2D 3's speculative contacts do: a body resting a hair from a pile
        // sleeps and wakes with it.
        for c in self.solver.constraints() {
            let (a, b) = (c.a, c.b);
            let kind = |rank: usize| bodies[self.order[rank]].body.kind();
            let touching = || {
                contacts
                    .pairs
                    .binary_search_by_key(&(self.ids[a], self.ids[b]), |pair| (pair.a, pair.b))
                    .is_ok_and(|at| contacts.pairs[at].touching)
            };
            match (kind(a), kind(b)) {
                (BodyKind::Dynamic, BodyKind::Dynamic) => join(&mut self.parents, a, b),
                // A body a moving kinematic body touches is kept awake.
                (BodyKind::Kinematic, BodyKind::Dynamic) if self.active[a] && touching() => {
                    bodies[self.order[b]].body.set_still_for(N::ZERO);
                }
                (BodyKind::Dynamic, BodyKind::Kinematic) if self.active[b] && touching() => {
                    bodies[self.order[a]].body.set_still_for(N::ZERO);
                }
                _ => {}
            }
        }
        self.least.clear();
        self.least.resize(count, TIME_TO_SLEEP);
        for rank in 0..count {
            let body = &bodies[self.order[rank]].body;
            if body.kind() == BodyKind::Dynamic && !body.is_asleep() {
                let root = self.root(rank);
                self.least[root] = self.least[root].min(body.still_for());
            }
        }
        for rank in 0..count {
            let body = &bodies[self.order[rank]].body;
            if body.kind() != BodyKind::Dynamic || body.is_asleep() {
                continue;
            }
            let root = self.root(rank);
            if self.least[root] >= TIME_TO_SLEEP {
                bodies[self.order[rank]].body.fall_asleep();
                self.stats.slept += 1;
            }
        }
    }

    fn find_pairs(&mut self, bodies: &[BodyEntry]) {
        let (_, index) = self.index.as_ref().expect("index built");
        for (rank, &body_index) in self.order.iter().enumerate() {
            if !self.active[rank] {
                continue;
            }
            let body = &bodies[body_index].body;
            let circle = self.circles[rank];
            let order = &self.order;
            let active = &self.active;
            let candidates = &mut self.candidates;
            index
                .overlap(circle.centre, circle.radius, |other| {
                    let other_rank = other.slot as usize;
                    if other_rank == rank {
                        return;
                    }
                    let other_kind = bodies[order[other_rank]].body.kind();
                    let dynamic =
                        body.kind() == BodyKind::Dynamic || other_kind == BodyKind::Dynamic;
                    let once = !active[other_rank] || other_rank > rank;
                    if dynamic && once {
                        candidates.push((rank.min(other_rank), rank.max(other_rank)));
                    }
                })
                .expect("validated circles");
        }
        self.candidates.sort_unstable();
    }
}
