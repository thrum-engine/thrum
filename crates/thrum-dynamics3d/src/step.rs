//! The 3D step: a soft-constraint solver with sub-steps in the portable rules profile.
//!
//! Each tick places every body's parts in `SIM-3D`'s derived `ColliderIndex`, wakes the sleeping
//! groups that something touched, finds the pairs of the bodies that move, and builds
//! feature-keyed four-point manifolds between them and against the `FixedLevel`. It solves those
//! contacts serially in canonical identity order, tests sensors by exact overlap, emits
//! partner-grouped events, and puts to sleep each group that has been still long enough. A tick
//! in which nothing moves ends as soon as it has seen that nothing changed.

mod cars;
mod constraint;
mod events;
mod fast;
mod floor;
mod groups;
mod input;
mod islands;
mod joints;
mod pairs;
mod ranks;
mod report;
mod seams;
mod solver;
mod sweep;
mod touch;
mod wide;

use thrum_core::{
    profile::Number as N,
    sim::{Crew, Executor},
};
use thrum_sim3d::{ColliderIndex, PartSlot, PlacedPart, overlap};

pub use self::input::{Joined, LevelInput, Material, Settings, StepError};
pub use self::joints::JointBreak;
pub use self::report::{Phase, StepStats};
use self::{
    cars::Cars,
    constraint::{Motion, Rates},
    events::{TouchingEntry, emit_partner_events, touching_entry},
    fast::Hearts,
    floor::Floors,
    islands::{End, Islands},
    joints::Joints,
    pairs::Pairs,
    ranks::Ranks,
    solver::solve,
    touch::{Given, Narrow},
    wide::Wide,
};
use crate::{
    BodyEntry, BodyKind,
    contacts::{ContactEntry, ContactEvent, ContactKey, Contacts, Press, SensorOverlap},
};

/// The fewest bodies that are awake for a step to have others help with it.
const CROWD: usize = 64;

/// Reusable work for [`BodyStep::step`] and [`BodyStep::step_with_level`].
/// Holds nothing a later tick depends on.
#[derive(Default)]
pub struct BodyStep {
    ranks: Ranks,
    islands: Islands,
    pairs: Pairs,
    contacts: Narrow,
    floors: Floors,
    hearts: Hearts,
    wide: Wide,
    motions: Vec<Motion>,
    placed_sensor_a: Vec<PlacedPart>,
    placed_sensor_b: Vec<PlacedPart>,
    joints: Joints,
    cars: Cars,
    next_entries: Vec<ContactEntry>,
    next_sensors: Vec<SensorOverlap>,
    next_left: Vec<BodyEntry>,
    touching_before: Vec<ContactKey>,
    touching_scratch: Vec<TouchingEntry>,
    pending_events: Vec<ContactEvent>,
    stats: StepStats,
    watch: Option<fn(Phase)>,
    executor: Executor,
}

impl BodyStep {
    /// Empty work buffers; they grow to the largest world stepped.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Have others help with the steps from here on. Whoever helps, and however many, a step gives the
    /// same bits: what is found is put in an order that identities give, and contacts are solved side
    /// by side only where neither can tell which came first.
    pub fn spread(&mut self, over: Executor) {
        self.executor = over;
    }

    /// Be told as each phase of a step ends, for whoever keeps a clock. A step has none of its own.
    pub fn watch(&mut self, ended: fn(Phase)) {
        self.watch = Some(ended);
    }

    fn ended(&self, phase: Phase) {
        if let Some(watch) = self.watch {
            watch(phase);
        }
    }

    /// What the last step did.
    pub fn stats(&self) -> StepStats {
        self.stats
    }

    /// Where the bodies that the last step moved pressed something, in a tick this long.
    pub fn presses(&self, tick: N) -> impl Iterator<Item = Press> + '_ {
        let contacts = self.contacts.constraints().iter();
        contacts.flat_map(move |contact| contact.pressed(&self.motions, tick))
    }

    /// The joints that broke in the last step, in identity order.
    pub fn breaks(&self) -> &[JointBreak] {
        self.joints.breaks()
    }

    /// The derived `SIM-3D` [`ColliderIndex`] containing every body's exact placed part shapes.
    pub fn index(&self) -> &ColliderIndex {
        self.ranks.index()
    }

    /// Map a `ColliderIndex` slot back to its owning `(body_id, part_id)`.
    pub fn resolve_slot(&self, slot: u32) -> Option<PartSlot> {
        self.ranks.placement().slots.get(slot as usize).copied()
    }

    /// All indexed part slot mappings in ascending slot order.
    pub fn slots(&self) -> &[PartSlot] {
        &self.ranks.placement().slots
    }

    /// Rebuild the derived `ColliderIndex` from the current body poses without stepping time.
    ///
    /// Preserves the previous index on refusal.
    ///
    /// # Errors
    /// Refuses duplicate identities, invalid bodies, or placed parts outside the query domain.
    ///
    /// # Panics
    /// More than `u32::MAX` placed parts.
    pub fn rebuild_index(&mut self, bodies: &[BodyEntry]) -> Result<(), StepError> {
        self.ranks.rebuild_index(bodies)
    }

    /// Advance every body one tick with no `FixedLevel` and discarding events.
    ///
    /// # Errors
    /// Same as [`Self::step_with_level`]. Nothing is changed on refusal.
    pub fn step(
        &mut self,
        settings: &Settings,
        bodies: &mut [BodyEntry],
        contacts: &mut Contacts,
    ) -> Result<(), StepError> {
        let mut ignored_events = Vec::new();
        self.step_with_level(0, settings, bodies, None, contacts, &mut ignored_events)
    }

    /// Advance every body one tick against optional `FixedLevel` geometry, update `contacts`,
    /// and append partner-grouped contact and sensor events to `events`.
    ///
    /// # Errors
    /// Invalid settings or level material, capacity overflow, a duplicate identity, or an
    /// invalid/out-of-domain body. Nothing is changed on refusal.
    ///
    /// # Panics
    /// More than `u32::MAX` bodies or placed parts.
    pub fn step_with_level(
        &mut self,
        tick: u64,
        settings: &Settings,
        bodies: &mut [BodyEntry],
        level: Option<LevelInput<'_>>,
        contacts: &mut Contacts,
        events: &mut Vec<ContactEvent>,
    ) -> Result<(), StepError> {
        let world = Joined {
            bodies,
            joints: &mut [],
            cars: &mut [],
        };
        self.step_joined(tick, settings, world, level, contacts, events)
    }

    /// Advance bodies, the joints between them and the cars among them one tick, as
    /// [`Self::step_with_level`] does bodies alone. A joint whose body is gone breaks, and so does
    /// one that carries more than it can: [`Self::breaks`] says which. A car uses up its wish.
    ///
    /// # Errors
    /// Same as [`Self::step_with_level`], and a joint or a car that cannot be. Nothing is changed
    /// on refusal.
    ///
    /// # Panics
    /// More than `u32::MAX` bodies or placed parts.
    pub fn step_joined(
        &mut self,
        tick: u64,
        settings: &Settings,
        world: Joined<'_>,
        level: Option<LevelInput<'_>>,
        contacts: &mut Contacts,
        events: &mut Vec<ContactEvent>,
    ) -> Result<(), StepError> {
        let Joined {
            bodies,
            joints,
            cars,
        } = world;
        input::validate(settings, bodies, level)?;
        self.ranks.order_bodies(bodies)?;
        self.ranks.validate_against_last(bodies, contacts)?;
        self.joints.order(&self.ranks, joints)?;
        self.cars.order(&self.ranks, cars)?;
        self.islands.note_surroundings(settings, level)?;
        self.ended(Phase::Order);
        self.ranks.place(bodies)?;
        self.ended(Phase::Place);
        self.stats = StepStats {
            indexed_parts: self.ranks.placement().slots.len(),
            ..StepStats::default()
        };
        let world = Joined {
            bodies,
            joints,
            cars,
        };
        if !self.islands.wake(
            &self.ranks,
            &self.joints,
            &self.cars,
            &mut self.stats,
            &world,
            level,
            contacts,
        ) {
            self.stats.asleep = self
                .islands
                .asleep()
                .iter()
                .filter(|&&asleep| asleep)
                .count();
            self.islands.keep_surroundings(contacts);
            return Ok(());
        }
        let awake = self
            .islands
            .waves()
            .iter()
            .filter(|&&wave| wave != 0)
            .count();
        let executor = if awake < CROWD {
            Executor::serial()
        } else {
            self.executor
        };
        executor
            .with_crew(|crew| self.advance(crew, tick, settings, world, level, contacts, events))
    }

    /// Advance the bodies that are awake, and what they wake.
    fn advance(
        &mut self,
        crew: &Crew,
        tick: u64,
        settings: &Settings,
        world: Joined<'_>,
        level: Option<LevelInput<'_>>,
        contacts: &mut Contacts,
        events: &mut Vec<ContactEvent>,
    ) -> Result<(), StepError> {
        let Joined {
            bodies,
            joints,
            cars,
        } = world;
        let active = self.islands.active(&self.ranks);
        self.pairs.begin(&active, settings, bodies);
        self.pairs
            .find_pairs(crew, &active, self.joints.apart(), bodies, 1);
        self.islands.wake_struck(
            &self.ranks,
            &mut self.pairs,
            &self.cars,
            self.joints.apart(),
            &mut self.stats,
            crew,
            settings,
            bodies,
            cars,
        );
        self.start_motions(bodies);
        self.ended(Phase::Pairs);
        let rates = Rates::new(settings);
        let active = self.islands.active(&self.ranks);
        self.stats.joints = self.joints.prepare(&active, &self.motions, bodies, joints);
        self.stats.cars = self.cars.prepare(
            &active,
            self.joints.apart(),
            &self.motions,
            settings,
            bodies,
            cars,
            level,
        );
        let given = Given {
            settings,
            rates: &rates,
            bodies,
            level,
        };
        self.contacts.find_contacts(
            &mut self.pairs,
            &active,
            &self.motions,
            &mut self.stats,
            crew,
            &given,
            contacts,
        )?;
        self.floors.ride(
            &active,
            &mut self.motions,
            self.contacts.constraints_mut(),
            settings,
            bodies,
        );
        self.ended(Phase::Touch);
        let (order, waves) = (self.ranks.order(), self.islands.waves());
        let movers = (0..order.len())
            .filter(|&rank| waves[rank] != 0)
            .map(|rank| (rank, &bodies[order[rank]].body))
            .filter(|(_, body)| body.kind() != BodyKind::Static);
        solve(
            crew,
            settings,
            &rates,
            &movers,
            &mut self.motions,
            (self.contacts.constraints_mut(), &mut self.wide),
            &mut self.joints,
            &mut self.cars,
        );
        self.ended(Phase::Solve);
        self.floors.hold_carried(
            order,
            &self.motions,
            self.contacts.constraints(),
            &self.joints,
            bodies,
        );
        self.hearts.hold(
            crew,
            &given,
            &self.ranks,
            self.joints.apart(),
            &mut self.pairs,
            &mut self.motions,
            self.contacts.constraints(),
        );
        self.ended(Phase::Hold);
        self.joints
            .read(&self.ranks, &self.motions, settings, bodies, joints);
        self.cars.read(&self.ranks, &self.motions, settings);
        self.evaluate_sensors(bodies, contacts)?;
        self.collect(tick, settings, contacts);

        let event_count = u32::try_from(self.pending_events.len()).expect("events fit u32");
        if event_count > settings.max_events {
            return Err(StepError::EventCapacity {
                count: event_count,
                limit: settings.max_events,
            });
        }
        self.islands.sleep(
            &self.ranks,
            &mut self.joints,
            &self.cars,
            &self.motions,
            self.contacts.constraints(),
            &mut self.stats,
            settings,
            bodies,
        );

        // Commit all mutations atomically now that every refusal check has passed.
        self.commit(bodies, contacts);
        self.joints
            .commit(&self.islands.active(&self.ranks), joints, contacts);
        self.cars.commit(self.islands.asleep(), cars, contacts);
        events.extend_from_slice(&self.pending_events);
        self.ended(Phase::Report);
        Ok(())
    }

    fn start_motions(&mut self, bodies: &[BodyEntry]) {
        self.motions.clear();
        for (rank, &index) in self.ranks.order().iter().enumerate() {
            let body = &bodies[index].body;
            let moves = self.islands.waves()[rank] != 0 && body.kind() != BodyKind::Static;
            self.motions.push(if moves {
                Motion::new(body)
            } else {
                Motion::FIXED
            });
        }
        // Every level piece shares one rank, past the last body's.
        self.motions.push(Motion::FIXED);
    }

    fn commit(&mut self, bodies: &mut [BodyEntry], contacts: &mut Contacts) {
        std::mem::swap(&mut contacts.entries, &mut self.next_entries);
        std::mem::swap(&mut contacts.sensors, &mut self.next_sensors);
        for (rank, &index) in self.ranks.order().iter().enumerate() {
            let body = &mut bodies[index].body;
            let dynamic = body.kind() == BodyKind::Dynamic;
            if self.islands.waves()[rank] == 0 {
                self.stats.asleep += usize::from(self.islands.asleep()[rank]);
                continue;
            }
            if body.kind() != BodyKind::Static {
                let motion = &self.motions[rank];
                let (position, turn) = motion.place(body);
                body.position = position;
                body.turn = turn;
                body.linear = motion.linear;
                body.angular = motion.angular;
            }
            body.clear_applied();
            if dynamic {
                self.stats.awake += 1;
                body.wake();
                body.rides = self.floors.rides(self.contacts.constraints(), rank);
                body.set_stillness(self.islands.still(rank));
                if self.islands.asleep()[rank] {
                    body.fall_asleep();
                }
            }
        }
        self.keep_left(bodies, contacts);
        self.islands.keep_surroundings(contacts);
        self.stats.active_constraints = self.contacts.constraints().len();
        self.stats.solved = self
            .contacts
            .constraints()
            .iter()
            .map(|c| c.points().len())
            .sum();
        self.stats.events = self.pending_events.len();
    }

    /// Record how this step leaves each body that sleeps or is not dynamic.
    fn keep_left(&mut self, bodies: &[BodyEntry], contacts: &mut Contacts) {
        let moved = |rank: usize| {
            let kind = bodies[self.ranks.order()[rank]].body.kind();
            self.islands.waves()[rank] != 0 && kind != BodyKind::Dynamic
        };
        let same = (self.ranks.disturbed(), self.stats.woke, self.stats.slept) == (0, 0, 0);
        if same && !(0..self.ranks.order().len()).any(moved) {
            return;
        }
        self.next_left.clear();
        let mut before = contacts.left.drain(..).peekable();
        for (rank, &index) in self.ranks.order().iter().enumerate() {
            let entry = &bodies[index];
            while before.next_if(|left| left.id < entry.id).is_some() {}
            let left = before.next_if(|left| left.id == entry.id);
            if self.islands.waves()[rank] == 0 {
                self.next_left.extend(left);
            } else if entry.body.kind() != BodyKind::Dynamic || self.islands.asleep()[rank] {
                self.next_left.push(entry.clone());
            }
        }
        drop(before);
        std::mem::swap(&mut contacts.left, &mut self.next_left);
    }

    fn evaluate_sensors(
        &mut self,
        bodies: &[BodyEntry],
        contacts: &Contacts,
    ) -> Result<(), StepError> {
        let mut next = std::mem::take(&mut self.next_sensors);
        next.clear();
        let rank = |id| self.ranks.ids().binary_search(&id).ok();
        next.extend(contacts.sensors.iter().filter(|pair| {
            rests(
                self.islands.waves(),
                rank(pair.a),
                rank(pair.b).map(End::Body),
            )
        }));
        for at in 0..self.pairs.sensors().len() {
            let (a, b) = self.pairs.sensors()[at];
            let mut placed_a = std::mem::take(&mut self.placed_sensor_a);
            let mut placed_b = std::mem::take(&mut self.placed_sensor_b);
            self.place_after(bodies, a, &mut placed_a)?;
            self.place_after(bodies, b, &mut placed_b)?;
            let overlaps = placed_a.iter().any(|pa| {
                placed_b
                    .iter()
                    .any(|pb| overlap(pa.shape, pb.shape).unwrap_or(false))
            });
            if overlaps {
                next.push(SensorOverlap {
                    a: self.ranks.ids()[a],
                    b: self.ranks.ids()[b],
                });
            }
            self.placed_sensor_a = placed_a;
            self.placed_sensor_b = placed_b;
        }
        next.sort_unstable();
        next.dedup();
        self.next_sensors = next;
        Ok(())
    }

    /// Place a body's parts where the tick leaves it.
    fn place_after(
        &self,
        bodies: &[BodyEntry],
        rank: usize,
        out: &mut Vec<PlacedPart>,
    ) -> Result<(), StepError> {
        let entry = &bodies[self.ranks.order()[rank]];
        let body = &entry.body;
        let (position, turn) = if self.islands.waves()[rank] == 0 || body.kind() == BodyKind::Static
        {
            (body.position, body.turn)
        } else {
            self.motions[rank].place(body)
        };
        out.clear();
        body.shape()
            .place_parts(position, turn, out)
            .map_err(|_| StepError::Body(entry.id))
    }

    /// Work out what touched, what to keep for the next tick and which events that makes.
    fn collect(&mut self, tick: u64, settings: &Settings, before: &Contacts) {
        self.next_entries.clear();
        self.touching_scratch.clear();
        self.touching_before.clear();
        let (waves, touching_before) = (self.islands.waves(), &mut self.touching_before);
        let mut old = before.entries.iter().zip(self.islands.ends()).peekable();
        // Contacts of a pair that does not move are kept as they were, and say nothing.
        let mut keep_until = |key: Option<ContactKey>, next: &mut Vec<ContactEntry>| {
            while let Some((entry, &(a, b))) =
                old.next_if(|(entry, _)| key.is_none_or(|key| entry.key <= key))
            {
                if rests(waves, a, b) {
                    next.push(*entry);
                } else if entry.touching {
                    touching_before.push(entry.key);
                }
            }
        };
        for contact in self.contacts.constraints() {
            keep_until(Some(contact.key), &mut self.next_entries);
            let entry = contact.kept();
            if entry.touching {
                self.touching_scratch.push(touching_entry(contact, &entry));
            }
            self.next_entries.push(entry);
            self.stats.deepest = self.stats.deepest.max(contact.overlap(&self.motions));
        }
        keep_until(None, &mut self.next_entries);

        emit_partner_events(
            tick,
            settings.report_threshold,
            &self.touching_before,
            &before.sensors,
            &self.touching_scratch,
            &self.next_sensors,
            &mut self.pending_events,
        );
    }
}

/// Whether neither end of a kept pair moves this tick, by `waves`, so that what is known about
/// the pair still holds.
fn rests(waves: &[u8], a: Option<usize>, b: Option<End>) -> bool {
    let still = |rank: usize| waves[rank] == 0;
    match (a, b) {
        (Some(a), Some(End::Body(b))) => still(a) && still(b),
        (Some(a), Some(End::Piece)) => still(a),
        _ => false,
    }
}
