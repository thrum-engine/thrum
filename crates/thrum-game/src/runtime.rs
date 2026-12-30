//! Tick admission and commit. The candidate and sealed contexts are values,
//! and only the runtime issues the permits to change a world.
use crate::{Entity, Error, Result, definition::restore::SaveRequest, run::input::TickInputs};
use std::{
    any::TypeId,
    sync::{Arc, Mutex},
};
use thrum_core::{
    StableId,
    profile::StateEncode,
    sim::{
        Edit, EditWriter, GameRuntime, HistoryError, HistoryGame, SystemId, TickGame, WorldRead,
    },
};

pub(crate) mod attempt;
mod candidate;
mod publication;
mod state;
pub(crate) use attempt::Candidate;
#[cfg(feature = "multiplayer")]
pub(crate) use candidate::EmissionRange;
pub(crate) use candidate::collect_entities;
use publication::ContextPool;
pub(crate) use publication::{PublishedContext, PublishedWorld};
pub(crate) use state::{
    AuthorityState, EntryCounts, EnvironmentState, PauseState, TransformHierarchy,
};
use state::{RandomStreams, RosterState, ScenePhaseState};

pub(crate) mod image;
#[cfg(test)]
mod resource_tests;

pub(crate) use crate::data::value::{Value, ValueRef};

pub(crate) use crate::run::requests::{Requests, SceneIntent, SceneValue, SceneValues, Transition};

pub(crate) use crate::definition::resources::Resources;

pub(crate) use crate::run::events::{Answer, EventBuffers};

pub(crate) use crate::input::orders::{PauseAsk, PauseRequest};

// Rules borrow the same ordered directory. The candidate is its only owner
// again before a barrier edits it, so the backing buffer stays reusable.
pub(crate) use crate::ids::LiveDirectory;

impl Candidate {
    pub(crate) fn for_program(
        program: &crate::execution::program::Program,
        capacity: usize,
    ) -> Self {
        let staging = if program.prefabs.is_empty() {
            crate::prefab::staging::Staging::default()
        } else {
            crate::prefab::staging::Staging::new(&program.columns, capacity)
        };
        Self {
            staging: Arc::new(Mutex::new(staging)),
            ..Self::default()
        }
    }

    /// Put back the switch and holds a dev step set aside to run its tick.
    #[cfg(feature = "dev")]
    pub(crate) fn restore_stepped_pause(&mut self) {
        if let Some(pause) = &mut self.state.pause {
            let (by, holds) = self.stepped_pause.take().unwrap_or_default();
            pause.by = by.or(holds.is_empty().then_some(crate::Player::FIRST));
            pause.holds = holds;
        }
    }
}

#[cfg(feature = "dev")]
pub(crate) use crate::run::input::WorldEdit;
pub(crate) enum Operation {
    Tick,
    Start(usize, ValueRef),
    Transition(Transition),
    Manual(crate::execution::Invocation<(), crate::execution::Immediate>),
    #[cfg(feature = "dev")]
    Edit(WorldEdit),
    /// Build the level that entering the running scene makes, and refuse the rest: the world stays
    /// as it was.
    #[cfg(feature = "dev")]
    Level(Arc<Mutex<Option<crate::level3d::Recipe>>>),
}

pub(crate) struct Authority {
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    #[cfg(feature = "dev")]
    pub(crate) profile: Option<crate::observation::profile::Profile>,
    pub(crate) state: AuthorityState,
    pub(crate) operation: Operation,
    pub(crate) program: Arc<crate::execution::program::Program>,
    pub(crate) bound: crate::run::bindings::WorldBindings,
    pub(crate) inputs: TickInputs,
}

pub(crate) fn history_error(error: HistoryError<Error>) -> Error {
    match error {
        HistoryError::Tick(error) => operation_result(error),
        error => Error::refused(
            "T0505",
            "test history",
            error.to_string(),
            "Rewind within the retained interval of the current run.",
        ),
    }
}

impl HistoryGame for Authority {
    type HistoryState = AuthorityState;
    type HistoryRecord = TickInputs;
    type TickRequest = TickInputs;
    fn history_revision(&self) -> u64 {
        0
    }
    fn history_state(&self) -> &AuthorityState {
        &self.state
    }
    fn restore_history_state(&mut self, state: &AuthorityState) {
        self.state.clone_from(state);
    }
    fn new_history_record(&self) -> TickInputs {
        TickInputs::default()
    }
    fn record_history_tick(&self, request: &TickInputs, record: &mut TickInputs) {
        record.clone_from(request);
    }
    fn prepare_history_tick(
        &mut self,
        _: &GameRuntime<Self>,
        _: u64,
        record: &TickInputs,
    ) -> Result {
        self.inputs.clone_from(record);
        Ok(())
    }
}

impl TickGame for Authority {
    type Error = Error;
    type Candidate = Candidate;
    type ParallelOutput = ();

    #[cfg(feature = "dev")]
    fn starts_timeline(&self) -> bool {
        self.inputs.edit.is_some() && self.state.paused() && !self.inputs.time_step
    }

    fn reset_candidate(&self, candidate: &mut Candidate) {
        candidate.execution.begin();
        candidate.state.clone_from(&self.state);
        #[cfg(feature = "dev")]
        candidate.layers.clone_from(&self.layers);
        #[cfg(feature = "multiplayer")]
        if let Some(emissions) = &mut candidate.control_emissions {
            emissions.clear();
        }
        #[cfg(feature = "multiplayer")]
        if let Some(newborns) = &mut candidate.newborns {
            newborns.clear();
        }
        candidate.end_motion();
        let (tiles, level_limit) = self.program.level(candidate.state.stage.scene);
        candidate.tiles.clone_from(tiles);
        candidate.level_limit = level_limit;
        candidate.content.clone_from(&self.program.content);
        candidate.level_order.reset();
        candidate.glyphs.clear();
        candidate.replaced_glyphs.clear();
        candidate.placed = None;
        candidate.asked = None;
        candidate
            .deal_names
            .clone_from(self.program.deals(candidate.state.stage.scene));
        candidate.prefabs.clone_from(&self.program.prefabs);
        candidate.staged_spawns = false;
        if !candidate.prefabs.is_empty() {
            candidate
                .staging
                .lock()
                .expect("prefab spawn staging")
                .clear();
        }
        candidate.events.clear();
        candidate.answered.clear();
        candidate.carried_arrivals = 0;
        candidate.outgoing_events.clear();
        candidate.offer_notices.clear();
        candidate.admission_paused = None;
        #[cfg(feature = "dev")]
        {
            candidate.stepped_pause = None;
        }
        *candidate.requests.lock().expect("requests lock") = Requests {
            next: if matches!(self.operation, Operation::Tick) {
                candidate.state.held.take()
            } else {
                None
            },
            ..Requests::default()
        };
        candidate.transition = None;
        candidate.resumed = false;
        candidate.restored = None;
        candidate.save_requests.clear();
        candidate.recycle_edits();
        candidate.shapes.clear();
        candidate.entities_valid = false;
        candidate.changed_entities.clear();
        candidate.staged_world_edits = false;
        candidate.departed.clear();
        candidate.spawned_entities.clear();
        candidate.retired_entities.clear();
        candidate.player_edits.clear();
    }

    fn profile_resource_encoding<'a>(
        &self,
        candidate: &'a Candidate,
    ) -> Option<&'a dyn StateEncode> {
        Some(&candidate.state)
    }

    fn has_rule_edits(&self, candidate: &Candidate) -> bool {
        candidate.shapes.pending()
    }

    fn settle_rule_edits(
        &self,
        barrier: &mut thrum_core::sim::RuleBarrier<'_>,
        candidate: &mut Candidate,
    ) -> Result {
        candidate.shapes.settle(
            barrier,
            self.rule_bindings(barrier.system_id()),
            &candidate.state.hierarchy.tree,
        )
    }

    fn after_rule_edits(
        &self,
        world: &WorldRead<'_>,
        candidate: &mut Candidate,
        tick: u64,
    ) -> Result {
        #[cfg(feature = "dev")]
        if let Some(mut trace) = candidate.trace.take() {
            trace.barrier(world, candidate, self.bindings());
            candidate.trace = Some(trace);
        }
        for &entity in &candidate.retired_entities {
            for seat in 0..crate::player::SEAT_COUNT {
                if let Some(occupant) = candidate.state.players.roster.occupant(seat)
                    && occupant.character == Some(entity)
                {
                    candidate
                        .state
                        .players
                        .roster
                        .get_mut(occupant.player)
                        .expect("current player")
                        .character = None;
                }
            }
        }
        if candidate.entities_valid
            && (!candidate.retired_entities.is_empty() || !candidate.spawned_entities.is_empty())
        {
            let entities = Arc::get_mut(&mut candidate.entities).expect("directory loans ended");
            if !candidate.retired_entities.is_empty() {
                candidate.derived.hierarchy_rows.invalidate();
                candidate.retired_entities.sort_unstable();
                let mut gone = candidate.retired_entities.iter().peekable();
                entities.retain(|(id, _)| {
                    while gone.next_if(|&old| old < id).is_some() {}
                    gone.peek() != Some(&id)
                });
            }
            for &entity in &candidate.spawned_entities {
                let handle = world
                    .handle(entity.stable())
                    .expect("new life in tentative world");
                entities.push((entity, handle));
            }
        }
        candidate.entities_at = candidate
            .entities_valid
            .then(|| (world.instance(), world.lives()));
        if candidate.state.environment.space_cell.is_some()
            && !candidate.spawned_entities.is_empty()
        {
            let mut space = candidate.derived.space.lock().expect("space births");
            let input = self
                .bindings()
                .spatial2d(world, &candidate.state.hierarchy.tree);
            space.newborn(input, &candidate.spawned_entities);
        }
        #[cfg(not(thrum_flat))]
        if candidate.state.environment.space3d && !candidate.spawned_entities.is_empty() {
            let mut space = candidate.derived.space3d.lock().expect("space births");
            let input = self
                .bindings()
                .spatial3d(world, &candidate.state.hierarchy.tree);
            space.newborn(input, &candidate.spawned_entities);
        }
        candidate.retired_entities.clear();
        candidate.spawned_entities.clear();
        candidate.recycle_edits();
        if std::mem::take(&mut candidate.staged_spawns) {
            candidate
                .staging
                .lock()
                .expect("prefab spawn staging")
                .clear();
        }
        let result = self.program.validate_queries(
            world,
            &candidate.state,
            &candidate.changed_entities,
            &candidate.state.hierarchy.tree,
            tick,
        );
        candidate.changed_entities.clear();
        candidate.staged_world_edits = false;
        result
    }

    fn reset_parallel_output(&self, (): &mut ()) {}
    fn merge_parallel(
        &self,
        _: SystemId,
        (): &mut (),
        _: &mut Candidate,
        _: u64,
        _: &mut EditWriter<'_, Candidate>,
    ) {
    }

    fn apply(&mut self, _: &WorldRead<'_>, _: u64, candidate: &Candidate) {
        #[cfg(feature = "dev")]
        self.layers.clone_from(&candidate.layers);
        let before = Arc::clone(&self.state.hierarchy.tree);
        self.state.clone_from(&candidate.state);
        self.state.hierarchy.tree_before =
            (!Arc::ptr_eq(&before, &self.state.hierarchy.tree)).then_some(before);
        let mut space = candidate.derived.space.lock().expect("motion scratch");
        #[cfg(not(thrum_flat))]
        let mut space3d = candidate.derived.space3d.lock().expect("motion scratch");
        if self.state.presentation {
            self.state.hierarchy.cuts.gather(
                &self.state.hierarchy.tree,
                self.state.hierarchy.tree_before.as_deref(),
                |cuts| {
                    space.cuts(cuts);
                    #[cfg(not(thrum_flat))]
                    space3d.cuts(cuts);
                },
            );
        }
        space.end_motion();
        #[cfg(not(thrum_flat))]
        space3d.end_motion();
    }
}

pub(crate) fn despawn_all(
    permit: &thrum_core::sim::StructuralPermit,
    edits: &mut EditWriter<'_, Candidate>,
    world: &WorldRead<'_>,
    staged_world_edits: &mut bool,
) {
    for slot in world.live_slots() {
        *staged_world_edits = true;
        edits.push(Edit::despawn(permit, slot.handle()));
    }
}

pub(crate) fn spawn_edit(
    permit: &thrum_core::sim::StructuralPermit,
    edits: &mut EditWriter<'_, Candidate>,
    candidate: &mut Candidate,
    id: StableId,
    value: crate::run::edits::Birth,
) {
    let index = candidate.spawns.len();
    candidate.spawns.push(value);
    candidate.staged_world_edits = true;
    edits.push(Edit::spawn(
        permit,
        id,
        index,
        |candidate, index, writer| candidate.spawns[index].fill(writer, &candidate.staging),
    ));
}

pub(crate) fn operation_result(error: thrum_core::sim::TickError<Error>) -> Error {
    match error {
        thrum_core::sim::TickError::Game(error) => error,
        error => Error::refused(
            "T0308",
            "world transaction",
            error.to_string(),
            "Correct the rule or increase Game::max_entities(..).",
        ),
    }
}

/// The session chooses which durable effects an endpoint may carry.
/// A guest never takes ownership of a lazy checkpoint.
#[derive(Clone, Copy)]
pub(crate) struct CommitPolicy {
    pub(crate) checkpoints: bool,
    pub(crate) digest: bool,
}

/// Everything emitted by one successful tick. No receipt is constructed
/// until history has committed both the columns and the resources.
pub(crate) struct CommittedTickRecord {
    pub(crate) endpoint: thrum_core::sim::RuntimeEndpoint,
    pub(crate) digest: Option<u64>,
    pub(crate) fresh_emissions: EventBuffers,
    pub(crate) save_requests: Vec<SaveRequest>,
    pub(crate) pose_cuts: Vec<Entity>,
    pub(crate) published: Option<PublishedWorld>,
    pub(crate) entering: bool,
    pub(crate) answered: Vec<Answer>,
    pub(crate) departed: Vec<(Entity, crate::Transform3d)>,
    pub(crate) outgoing: Vec<(TypeId, usize)>,
    #[cfg(feature = "multiplayer")]
    pub(crate) control_emissions: Option<Vec<EmissionRange>>,
}

impl CommittedTickRecord {
    fn new(endpoint: thrum_core::sim::RuntimeEndpoint) -> Self {
        Self {
            endpoint,
            digest: None,
            published: None,
            entering: false,
            fresh_emissions: EventBuffers::default(),
            save_requests: Vec::new(),
            pose_cuts: Vec::new(),
            answered: Vec::new(),
            departed: Vec::new(),
            outgoing: Vec::new(),
            #[cfg(feature = "multiplayer")]
            control_emissions: None,
        }
    }

    /// The outgoing scene's emissions go to inboxes, but never to the
    /// incoming scene's frame functions.
    pub(crate) fn unseen_from(&self) -> impl Fn(TypeId) -> usize + '_ {
        move |kind| {
            self.outgoing
                .iter()
                .find(|(outgoing, _)| *outgoing == kind)
                .map_or(0, |(_, count)| *count)
        }
    }

    fn receive(&mut self, candidate: &mut Candidate, checkpoints: bool) {
        use std::mem::swap;
        self.entering = matches!(candidate.transition, Some(Transition::Scene(..)));
        swap(&mut self.fresh_emissions, &mut candidate.events);
        swap(&mut self.answered, &mut candidate.answered);
        swap(&mut self.departed, &mut candidate.departed);
        swap(&mut self.outgoing, &mut candidate.outgoing_events);
        if checkpoints {
            swap(&mut self.save_requests, &mut candidate.save_requests);
        }
        #[cfg(feature = "multiplayer")]
        if let Some(ranges) = &mut candidate.control_emissions {
            swap(self.control_emissions.get_or_insert_with(Vec::new), ranges);
        } else {
            self.control_emissions = None;
        }
        // Entry has already announced these characters. The first running
        // tick carries them solely so the rules get to see them. Rebase all
        // offsets into the compacted buffer at the same boundary.
        let carried = std::mem::take(&mut candidate.carried_arrivals);
        if carried != 0 {
            self.fresh_emissions
                .discard_prefix::<crate::CharacterSpawned>(carried);
            let arrivals = TypeId::of::<crate::CharacterSpawned>();
            for (kind, range) in &mut self.answered {
                if *kind == arrivals {
                    range.start = range.start.saturating_sub(carried);
                    range.end = range.end.saturating_sub(carried);
                }
            }
            for (kind, count) in &mut self.outgoing {
                if *kind == arrivals {
                    *count = count.saturating_sub(carried);
                }
            }
            #[cfg(feature = "multiplayer")]
            for range in self.control_emissions.iter_mut().flatten() {
                if range.kind == arrivals {
                    range.start = range.start.saturating_sub(carried);
                    range.end = range.end.saturating_sub(carried);
                }
            }
        }
    }
}

/// A trip can return several ticks, including ticks without pictures.
/// Recycle the vectors, releasing any page lease immediately on consumption.
#[derive(Default)]
pub(crate) struct TripOutputs {
    ready: std::collections::VecDeque<CommittedTickRecord>,
    spare: Vec<CommittedTickRecord>,
    contexts: ContextPool,
}

impl TripOutputs {
    pub(crate) fn seal(
        &mut self,
        authority: &Authority,
        runtime: &GameRuntime<Authority>,
        page: Arc<thrum_core::sim::PublicationPage>,
    ) -> PublishedWorld {
        let context = self.contexts.seal(&authority.state, |context| {
            #[cfg(feature = "dev")]
            context.layers.clone_from(&authority.layers);
            #[cfg(not(thrum_flat))]
            authority.collect_bodies(runtime, &mut context.bodies, &page);
            #[cfg(thrum_flat)]
            let _ = (context, runtime);
        });
        PublishedWorld {
            page,
            context,
            confirmed_context: None,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn confirmed(&mut self, state: &AuthorityState) -> Arc<PublishedContext> {
        self.contexts.seal(state, |_| {})
    }

    pub(crate) fn pending(&self) -> usize {
        self.ready.len()
    }
    pub(crate) fn commit(
        &mut self,
        runtime: &GameRuntime<Authority>,
        authority: &Authority,
        candidate: &mut Candidate,
        publish: bool,
        policy: CommitPolicy,
    ) {
        let state = &authority.state;
        let endpoint = runtime.endpoint();
        let mut next = self
            .spare
            .pop()
            .unwrap_or_else(|| CommittedTickRecord::new(endpoint));
        next.endpoint = endpoint;
        next.published = publish
            .then(|| runtime.latest())
            .flatten()
            .filter(|page| page.id().tick == endpoint.tick())
            .map(|page| self.seal(authority, runtime, page));
        next.digest = policy.digest.then(|| {
            runtime
                .world_digest(state, |_, _| {})
                .expect("all SDK columns have canonical encoding")
        });
        state
            .hierarchy
            .cuts
            .identities()
            .clone_into(&mut next.pose_cuts);
        next.receive(candidate, policy.checkpoints);
        self.ready.push_back(next);
    }

    pub(crate) fn take(&mut self) -> CommittedTickRecord {
        self.ready
            .pop_front()
            .expect("only committed ticks have output")
    }

    pub(crate) fn recycle(&mut self, mut record: CommittedTickRecord) {
        record.published = None;
        record.fresh_emissions.clear();
        record.save_requests.clear();
        record.answered.clear();
        record.departed.clear();
        record.outgoing.clear();
        #[cfg(feature = "multiplayer")]
        if let Some(ranges) = &mut record.control_emissions {
            ranges.clear();
        }
        self.spare.push(record);
    }
}

#[cfg(not(thrum_flat))]
impl Authority {
    fn collect_bodies(
        &self,
        runtime: &GameRuntime<Self>,
        bodies: &mut Vec<crate::ids::model::BodyPose>,
        page: &thrum_core::sim::PublicationPage,
    ) {
        let Some(permit) = self.bindings().try_read::<crate::Ragdoll>() else {
            return;
        };
        let world = runtime.read();
        let column = world.column(permit).expect("bound body column");
        page.visit(|handle, stable| {
            if let Some(doll) = column.at_slot(handle.slot) {
                let name = doll.0.name();
                bodies.push(crate::ids::model::BodyPose {
                    handle,
                    stable: stable.0,
                    limbs: name.id,
                    label: name.label,
                    shown: doll.0.shown(),
                });
            }
        });
        bodies.sort_unstable_by_key(|fall| fall.stable);
    }
}
