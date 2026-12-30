//! Committed inputs, mutable state and callback views for one character in the act pass.

use super::cursor::{ActiveRoutine, Cursor, FrameState};
use super::outbox::ActOutbox;
use super::record::Doing;
use super::types::{EndStepCtx, Ending, Step, StepKind, StepView};
use super::wants::{CharacterWants, NavGate, NavLink, RouteStatus};
use crate::{
    About, BaseMover, Choice, DayClock, Entity, Holds, Memory, SpotRef, Spots, ToldPercept,
};
use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

/// Read-only per-character inputs to the act pass.
pub struct ActInput<'a, Ctx> {
    /// The character.
    pub character: Entity,
    /// Committed position on this tick.
    pub position: Vector3,
    /// Current tick.
    pub tick: u64,
    /// Tick duration in seconds.
    pub dt: Number,
    /// Deterministic seed for keyed random draws.
    pub seed: u64,
    /// Route status written by the host's routes pass.
    pub route_status: RouteStatus,
    /// Committed smart object spots table.
    pub spots: &'a Spots,
    /// Read-only world/fixture context.
    pub world: &'a Ctx,
    /// Lookup for any entity's committed position (`None` if despawned).
    pub entity_place: &'a dyn Fn(Entity) -> Option<Vector3>,
}

/// Mutable per-character state updated by the act pass.
pub struct ActState<'a, Char = (), State = (), Val = (), Evt = ()> {
    /// Routine cursor (world state).
    pub cursor: &'a mut Cursor<State, Val>,
    /// Layered wants (world state).
    pub wants: &'a mut CharacterWants,
    /// Optional scored choice (world state).
    pub choice: Option<&'a mut Choice>,
    /// Character's own component(s) mutable by custom steps and ending functions.
    pub char_data: &'a mut Char,
    /// Outbox for claims, releases, step events and routine-ended events.
    pub outbox: &'a mut ActOutbox<Evt>,
    /// Optional diagnostic record (not world state).
    pub doing: Option<&'a mut Doing>,
    /// Optional committed holds table (carried things and held bodies).
    pub holds: Option<&'a Holds>,
    /// Optional character percept memory (world state), used for known targets, telling noises,
    /// and `StepKind::ForgetTarget`.
    pub memory: Option<&'a mut Memory>,
    /// Base mover for this character (engine walk or control function).
    pub base_mover: BaseMover,
    /// Optional host day clock for day-clock waits (`WaitUntilMoment`, `AsleepUntil`).
    pub day_clock: Option<&'a DayClock>,
}

impl<'a, Char, State, Val, Evt> ActState<'a, Char, State, Val, Evt> {
    /// Build an [`ActState`] with no choice, no `Doing` record, no `Holds` table, no `Memory`,
    /// and [`BaseMover::EngineWalk`].
    pub fn new(
        cursor: &'a mut Cursor<State, Val>,
        wants: &'a mut CharacterWants,
        char_data: &'a mut Char,
        outbox: &'a mut ActOutbox<Evt>,
    ) -> Self {
        Self {
            cursor,
            wants,
            choice: None,
            char_data,
            outbox,
            doing: None,
            holds: None,
            memory: None,
            base_mover: BaseMover::EngineWalk,
            day_clock: None,
        }
    }

    /// Attach the character's scored choice.
    #[must_use]
    pub fn with_choice(mut self, choice: &'a mut Choice) -> Self {
        self.choice = Some(choice);
        self
    }

    /// Attach an optional diagnostic `Doing` record.
    #[must_use]
    pub fn with_doing(mut self, doing: Option<&'a mut Doing>) -> Self {
        self.doing = doing;
        self
    }

    /// Attach the committed [`Holds`] table for carried things and held bodies.
    #[must_use]
    pub fn with_holds(mut self, holds: &'a Holds) -> Self {
        self.holds = Some(holds);
        self
    }

    /// Attach the character's percept [`Memory`].
    #[must_use]
    pub fn with_memory(mut self, memory: &'a mut Memory) -> Self {
        self.memory = Some(memory);
        self
    }

    /// Set the character's base mover (engine walk or control function).
    #[must_use]
    pub fn with_base_mover(mut self, base_mover: BaseMover) -> Self {
        self.base_mover = base_mover;
        self
    }

    /// Attach the host's [`DayClock`] for day-clock wait steps.
    #[must_use]
    pub fn with_day_clock(mut self, day_clock: Option<&'a DayClock>) -> Self {
        self.day_clock = day_clock;
        self
    }
}

pub(super) fn effective_carried<State, Val>(
    active: Option<&ActiveRoutine<State, Val>>,
    holds: Option<&Holds>,
    character: Entity,
) -> Option<Entity> {
    active
        .and_then(ActiveRoutine::effective_carried)
        .or_else(|| holds.and_then(|h| h.rule_carried_by(character)))
}

pub(super) fn effective_held_body<State, Val>(
    active: Option<&ActiveRoutine<State, Val>>,
    holds: Option<&Holds>,
    character: Entity,
) -> Option<Entity> {
    active
        .and_then(ActiveRoutine::effective_held_body)
        .or_else(|| {
            holds
                .and_then(|h| h.rule_held_body_by(character))
                .map(|e| e.target)
        })
}

pub(super) fn about_place<Ctx>(
    about: About,
    input: &ActInput<'_, Ctx>,
    memory: Option<&Memory>,
) -> Option<Vector3> {
    about.place(memory, Some(input.spots), input.entity_place)
}

pub(super) fn resolve_told_target(about: About, memory: Option<&Memory>) -> Option<ToldPercept> {
    let mem = memory?;
    match about {
        About::Percept { id, .. } => mem.by_id(id).map(ToldPercept::from_percept),
        About::Entity(entity) => mem.of(entity).map(ToldPercept::from_percept),
        About::Nothing | About::Spot(_) | About::Point { .. } => None,
    }
}

pub(super) fn make_view<'a, Ctx, State, Val>(
    input: &'a ActInput<'a, Ctx>,
    active: &'a ActiveRoutine<State, Val>,
    holds: Option<&'a Holds>,
    memory: Option<&'a Memory>,
    started_tick: u64,
) -> StepView<'a, Ctx, Val> {
    let spot = active.effective_spot();
    let spot_place = spot.and_then(|s| input.spots.pose(s).map(|(p, _)| p));
    StepView {
        character: input.character,
        tick: input.tick,
        started_tick,
        elapsed_ticks: input.tick.saturating_sub(started_tick),
        dt: input.dt,
        about: active.about,
        about_place: about_place(active.about, input, memory),
        spot,
        spot_place,
        carried: effective_carried(Some(active), holds, input.character),
        held_body: effective_held_body(Some(active), holds, input.character),
        link: None,
        gate: None,
        value: &active.value,
        world: input.world,
        seed: input.seed,
    }
}

pub(super) enum LeafTick {
    Running,
    Ended(Ending),
}

#[derive(Clone, Copy)]
pub(super) struct EndingContext {
    pub(super) about: About,
    pub(super) about_pos: Option<Vector3>,
    pub(super) spot: Option<SpotRef>,
    pub(super) spot_place: Option<Vector3>,
    pub(super) carried: Option<Entity>,
    pub(super) held_body: Option<Entity>,
    pub(super) link: Option<NavLink>,
    pub(super) gate: Option<NavGate>,
}

pub(super) fn ending_context<Ctx, State, Val>(
    active: &ActiveRoutine<State, Val>,
    input: &ActInput<'_, Ctx>,
    holds: Option<&Holds>,
    memory: Option<&Memory>,
) -> EndingContext {
    let spot = active.effective_spot();
    EndingContext {
        about: active.about,
        about_pos: about_place(active.about, input, memory),
        spot,
        spot_place: spot.and_then(|s| input.spots.pose(s).map(|(p, _)| p)),
        carried: effective_carried(Some(active), holds, input.character),
        held_body: effective_held_body(Some(active), holds, input.character),
        link: None,
        gate: None,
    }
}

pub(super) fn call_ending_fn<Ctx, Char, State, Val, Evt>(
    step: &Step<Ctx, Char, State, Val, Evt>,
    frame: &FrameState<State>,
    ending: Ending,
    input: &ActInput<'_, Ctx>,
    ectx: &EndingContext,
    target: (&mut Val, &mut Char, &mut ActOutbox<Evt>),
) {
    let (value, char_data, outbox) = target;
    if let StepKind::Custom {
        end: Some(end_fn), ..
    } = &step.kind
    {
        let mut ctx = EndStepCtx {
            character: input.character,
            tick: input.tick,
            started_tick: frame.started_tick,
            dt: input.dt,
            about: ectx.about,
            about_place: ectx.about_pos,
            spot: ectx.spot,
            spot_place: ectx.spot_place,
            carried: ectx.carried,
            held_body: ectx.held_body,
            link: ectx.link,
            gate: ectx.gate,
            world: input.world,
            seed: input.seed,
            character_data: char_data,
            routine_value: value,
            events: &mut outbox.step_events,
        };
        end_fn(&mut ctx, ending, &frame.step_state);
    }
}
