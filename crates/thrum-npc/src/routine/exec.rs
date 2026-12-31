//! Execution of routines in the act pass, two-phase spot settlement, rule-started routines,
//! despawn handling, and choice integration.

mod leaf;
use leaf::{
    begin_exit, end_whole_routine, exit_wants, fill_doing, finish_leaf, interrupt_below,
    run_leaf_step,
};

use super::claims::transfer_spot_with_routines;
use super::context::{ActInput, ActState, LeafTick};
use super::cursor::{ActiveRoutine, AfterExit, Cursor, FrameState, PendingStart, SideStack};
use super::lookup::{resolve_step, resolve_step_at, resolve_step_from};
use super::outbox::ActOutbox;
use super::side::{finish_side_claims, run_side_steps};
use super::steps::enclosing_subroutine_depth;
use super::types::{
    Ending, FailReason, Repeat, RoutineFailure, RoutineId, RoutineSet, StartRefused, Step, StepKind,
};
use super::wants::{CharacterWants, WantSet};
use crate::{
    About, BaseMover, Choice, ClaimEnded, Entity, HoldRefused, Holds, Memory, Mind, Reason,
    Scoring, Spots, ThinkView, Wake, Why, think,
};

/// Run the think pass for a character that may have a running routine or be held by another
/// character.
pub fn think_with_routine_and_holds<State, Val>(
    character: Entity,
    target: (&mut Choice, &mut Cursor<State, Val>),
    holds: Option<&Holds>,
    tick: u64,
    mind: &Mind<'_>,
    scoring: &mut Scoring,
    score: impl FnOnce(&ThinkView, &mut Scoring),
    why: Option<&mut Why>,
) -> bool {
    let (choice, cursor) = target;
    let body_holder = holds
        .and_then(|h| h.body_held_by(character))
        .map(|(h, _)| h);
    if body_holder.is_some() || cursor.holds_choice() {
        choice.changed = false;
        if body_holder.is_some() {
            // Keep Wake::LetGo armed so the character scores on its first think pass after
            // release regardless of cadence, with no commitment bonus or minimum stay.
            choice.wake = Some(Wake::LetGo);
        }
        if !choice.due(mind.cadence, tick) {
            return false;
        }
        let elapsed = tick.saturating_sub(choice.last);
        choice.last = tick;
        if body_holder.is_none() {
            choice.wake = None;
        }
        cursor.last_think_tick = tick;
        if let Some(why) = why {
            let reason = if let Some(holder) = body_holder {
                Reason::HeldByHolder(holder)
            } else if cursor
                .active
                .as_ref()
                .is_some_and(ActiveRoutine::crossing_holds_choice)
            {
                Reason::HeldByCrossing
            } else if cursor.step_holding_choice {
                Reason::HeldByStep
            } else {
                Reason::Held
            };
            *why = Why {
                character,
                tick,
                elapsed,
                before: choice.option.map(|o| (o, choice.about)),
                reason: Some(reason),
                bonus: mind.commitment.bonus,
                ..Why::default()
            };
        }
        return true;
    }
    let last_failure = cursor.last_failure;
    let ran = think(
        character,
        choice,
        tick,
        mind,
        scoring,
        |view, s| {
            let view = ThinkView {
                last_failure,
                ..*view
            };
            score(&view, s);
        },
        why,
    );
    if ran {
        cursor.last_think_tick = tick;
        cursor.last_failure = None;
    }
    ran
}

/// Run the think pass for a character that may have a running routine, holds, and percept memory.
///
/// If the active routine is about a percept that has left `memory` (and was not explicitly
/// forgotten by `StepKind::ForgetTarget`), marks the option done and records [`FailReason::Lost`]
/// before scoring so the scoring sees the failure and applies no bonus or minimum stay.
pub fn think_with_routine_and_memory<Ctx, Char, State, Val, Evt>(
    character: Entity,
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    target: (&mut Choice, &mut Cursor<State, Val>),
    context: (Option<&Holds>, Option<&Memory>),
    tick: u64,
    mind: &Mind<'_>,
    scoring: &mut Scoring,
    score: impl FnOnce(&ThinkView, &mut Scoring),
    why: Option<&mut Why>,
) -> bool {
    let (choice, cursor) = target;
    let (holds, memory) = context;
    let body_holder = holds
        .and_then(|h| h.body_held_by(character))
        .map(|(h, _)| h);
    let percept_lost = body_holder.is_none()
        && memory.is_some_and(|mem| {
            cursor.active.as_ref().is_some_and(|active| {
                !active.target_forgotten
                    && matches!(active.about, About::Percept { id, .. } if mem.by_id(id).is_none())
            })
        });
    if percept_lost {
        if let Some(active) = cursor.active.as_ref() {
            let step_index = if active.frames.is_empty() {
                0
            } else {
                resolve_step(routines, active.routine, &active.frames).index
            };
            if let RoutineId::Option(option) = active.routine {
                cursor.last_failure = Some(RoutineFailure {
                    option,
                    step_index,
                    reason: Some(FailReason::Lost),
                    timed_out: false,
                    tick,
                });
            }
            if active.rule_started {
                choice.wake = Some(Wake::LetGo);
            } else {
                choice.done();
            }
        }
        let last_failure = cursor.last_failure;
        let ran = think(
            character,
            choice,
            tick,
            mind,
            scoring,
            |view, s| {
                let view = ThinkView {
                    last_failure,
                    ..*view
                };
                score(&view, s);
            },
            why,
        );
        if ran {
            cursor.last_think_tick = tick;
            cursor.last_failure = None;
        }
        return ran;
    }
    think_with_routine_and_holds(
        character,
        (choice, cursor),
        holds,
        tick,
        mind,
        scoring,
        score,
        why,
    )
}

/// Run the think pass for a character that may have a running routine.
///
/// Respects choice holds from a running step or rule-started routine, passes `last_failure` to the
/// think function via [`ThinkView::last_failure`], and records `cursor.last_think_tick` so
/// `Repeat::Forever` knows when the character thought again.
pub fn think_with_routine<State, Val>(
    character: Entity,
    target: (&mut Choice, &mut Cursor<State, Val>),
    tick: u64,
    mind: &Mind<'_>,
    scoring: &mut Scoring,
    score: impl FnOnce(&ThinkView, &mut Scoring),
    why: Option<&mut Why>,
) -> bool {
    think_with_routine_and_holds(character, target, None, tick, mind, scoring, score, why)
}

/// Start a routine directly from a rule (an option's routine or a standalone named routine).
///
/// Interrupts any currently running routine (unless its running step holds the choice, in which
/// case this returns `Err(StartRefused::StepHoldsChoice)` and leaves the running routine
/// untouched). Holds the choice until the started routine ends.
///
/// # Errors
/// [`StartRefused::UnknownRoutine`] or [`StartRefused::StepHoldsChoice`].
pub fn start_routine<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
    routine: RoutineId,
    about: About,
    value: Val,
) -> Result<(), StartRefused>
where
    State: Default,
    Val: Default,
{
    let Some(decl) = routines.get(routine) else {
        return Err(StartRefused::UnknownRoutine);
    };
    if state
        .holds
        .is_some_and(|h| h.body_held_by(input.character).is_some())
    {
        return Err(StartRefused::Held);
    }
    if state.base_mover == BaseMover::ControlFunction && decl.contains_moving_body_step() {
        return Err(StartRefused::ControlFunctionCannotMoveBody);
    }
    if state.cursor.step_holding_choice {
        return Err(StartRefused::StepHoldsChoice);
    }
    if state.cursor.exit.is_some() {
        state.cursor.pending_start = Some(PendingStart {
            routine,
            about,
            value,
        });
        return Ok(());
    }
    if state.cursor.active.is_some() {
        let exit = end_whole_routine(routines, input, state, Ending::Interrupted, false);
        if let Some(exit) = exit {
            state.cursor.pending_start = Some(PendingStart {
                routine,
                about,
                value,
            });
            begin_exit(
                state.cursor,
                state.wants,
                exit,
                input.tick,
                AfterExit::StartNext,
            );
            fill_doing(routines, input, state);
            return Ok(());
        }
    }
    if let Some(ch) = state.choice.as_deref_mut() {
        ch.changed = false;
    }
    begin_routine(state.cursor, routine, about, value, input.tick, true);
    step_active(routines, input, state);
    sync_wants_and_hold(routines, state.cursor, state.wants);
    fill_doing(routines, input, state);
    Ok(())
}

/// Handle a character despawning, releasing its spots, putting down any carried thing at its last
/// place (without despawning the thing), and letting go of any held body.
pub fn despawn_character_with_holds<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    spots: &mut Spots,
    holds: &mut Holds,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    if state.cursor.active.is_some() {
        let _ = end_whole_routine(routines, input, state, Ending::Interrupted, false);
    }
    state.cursor.exit = None;
    state.cursor.pending_start = None;
    state.cursor.step_holding_choice = false;
    state.wants.step = WantSet::default();
    spots.holder_despawned(input.character);
    holds.holder_despawned(
        input.character,
        input.position,
        &mut state.outbox.carry_commands,
        &mut state.outbox.body_released,
    );
    holds.target_despawned(input.character);
    fill_doing(routines, input, state);
}

/// Interrupt a character's running routine when another character takes hold of its body.
pub fn interrupt_held_body<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    if state.cursor.active.is_some() {
        let _ = end_whole_routine(routines, input, state, Ending::Interrupted, false);
    }
    if let Some(ch) = state.choice.as_deref_mut() {
        ch.wake = Some(Wake::LetGo);
    }
    state.cursor.exit = None;
    state.cursor.pending_start = None;
    state.cursor.step_holding_choice = false;
    state.wants.step = WantSet::default();
    fill_doing(routines, input, state);
}

/// Handle a character despawning: if a routine is running, ends it as `Interrupted`, calls every
/// running step's ending function once with `Interrupted`, frees held/kept spots, and emits one
/// [`RoutineEnded`] event. Sends no event if no routine was running.
pub fn despawn_character<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    spots: &mut Spots,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    if state.cursor.active.is_some() {
        let _ = end_whole_routine(routines, input, state, Ending::Interrupted, false);
    }
    state.cursor.exit = None;
    state.cursor.pending_start = None;
    state.cursor.step_holding_choice = false;
    state.wants.step = WantSet::default();
    spots.holder_despawned(input.character);
    fill_doing(routines, input, state);
}

/// Phase 1 of the act pass for one character. Reads committed state and writes only this
/// character's cursor, wants, data, outbox and optional `Doing` record.
pub fn act_character<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    // If another character holds this character's body, its own routine cannot run.
    if state
        .holds
        .is_some_and(|h| h.body_held_by(input.character).is_some())
    {
        if state.cursor.active.is_some() {
            let _ = end_whole_routine(routines, input, state, Ending::Interrupted, false);
        }
        if let Some(ch) = state.choice.as_deref_mut() {
            ch.wake = Some(Wake::LetGo);
        }
        state.cursor.exit = None;
        state.cursor.pending_start = None;
        state.cursor.step_holding_choice = false;
        state.wants.step = WantSet::default();
        fill_doing(routines, input, state);
        return;
    }

    if let Some(exit) = &mut state.cursor.exit {
        if exit.started_tick == input.tick {
            state.wants.step = exit_wants(exit.activity);
            state.cursor.step_holding_choice = false;
            fill_doing(routines, input, state);
            return;
        }
        if exit.remaining_ticks > 0 {
            exit.remaining_ticks -= 1;
            state.wants.step = exit_wants(exit.activity);
            state.cursor.step_holding_choice = false;
            fill_doing(routines, input, state);
            return;
        }
        let after = exit.after;
        state.cursor.exit = None;
        if after == AfterExit::ContinueRoutine
            && let Some(ch) = state.choice.as_deref()
            && let Some(active) = &state.cursor.active
            && !active.rule_started
            && choice_differs(ch, active)
        {
            let _ = end_whole_routine(routines, input, state, Ending::Interrupted, false);
        }
    }

    if state
        .cursor
        .active
        .as_ref()
        .is_some_and(|a| a.rule_started && a.started_tick == input.tick)
    {
        sync_wants_and_hold(routines, state.cursor, state.wants);
        fill_doing(routines, input, state);
        return;
    }

    // Sync cached place for any About::Percept while the percept is still in memory.
    if let Some(mem) = state.memory.as_deref() {
        if let Some(active) = state.cursor.active.as_mut()
            && !active.target_forgotten
            && let About::Percept { id, place } = &mut active.about
            && let Some(percept) = mem.by_id(*id)
        {
            *place = percept.place;
        }
        if let Some(ch) = state.choice.as_deref_mut()
            && let About::Percept { id, place } = &mut ch.about
            && let Some(percept) = mem.by_id(*id)
        {
            *place = percept.place;
        }
    }

    // If the active routine is about a percept that left memory (aged out, evicted, or forgotten
    // by a rule, not by `ForgetTarget`), end the routine as Failed(Lost) before checking
    // `choice_differs` so it ends as failed rather than interrupted even if think already ran.
    let percept_lost = state.memory.as_deref().is_some_and(|mem| {
        state.cursor.active.as_ref().is_some_and(|active| {
            !active.target_forgotten
                && matches!(active.about, About::Percept { id, .. } if mem.by_id(id).is_none())
        })
    });
    if percept_lost {
        let already_thought_this_tick = state.cursor.last_think_tick == input.tick
            && state.choice.as_deref().is_some_and(|ch| {
                !matches!(ch.wake, Some(Wake::Done | Wake::LetGo))
                    && state
                        .cursor
                        .active
                        .as_ref()
                        .is_some_and(|active| choice_differs(ch, active))
            });
        let exit = end_whole_routine(
            routines,
            input,
            state,
            Ending::Failed(FailReason::Lost),
            !already_thought_this_tick,
        );
        if let Some(exit) = exit {
            begin_exit(
                state.cursor,
                state.wants,
                exit,
                input.tick,
                AfterExit::StartNext,
            );
            fill_doing(routines, input, state);
            return;
        }
    }

    if let Some(pending) = state.cursor.pending_start.take() {
        if state.cursor.active.is_some() {
            let _ = end_whole_routine(routines, input, state, Ending::Interrupted, false);
        }
        begin_routine(
            state.cursor,
            pending.routine,
            pending.about,
            pending.value,
            input.tick,
            true,
        );
    } else if let Some(ch) = state.choice.as_deref() {
        let should_interrupt = state.cursor.active.as_ref().is_some_and(|active| {
            !active.rule_started
                && !active.target_forgotten
                && !state.cursor.step_holding_choice
                && choice_differs(ch, active)
        });
        if should_interrupt {
            let exit = end_whole_routine(routines, input, state, Ending::Interrupted, false);
            if let Some(exit) = exit {
                begin_exit(
                    state.cursor,
                    state.wants,
                    exit,
                    input.tick,
                    AfterExit::StartNext,
                );
                fill_doing(routines, input, state);
                return;
            }
        } else if let Some(active) = state.cursor.active.as_mut()
            && !active.rule_started
            && !choice_differs(ch, active)
            && matches!(ch.about, About::Point { .. })
        {
            // A point that moved between two scorings is the same candidate: update the target
            // place without restarting the routine.
            active.about = ch.about;
        }
        if state.cursor.active.is_none()
            && let Some(ch) = state.choice.as_deref()
            && !matches!(ch.wake, Some(Wake::Done | Wake::LetGo))
            && let Some(opt) = ch.option
            && routines.has_option(opt)
        {
            begin_routine(
                state.cursor,
                RoutineId::Option(opt),
                ch.about,
                Val::default(),
                input.tick,
                false,
            );
        }
    }

    if state.cursor.active.is_some() {
        step_active(routines, input, state);
    }

    sync_wants_and_hold(routines, state.cursor, state.wants);
    fill_doing(routines, input, state);
}

/// Phase 2 of the act pass with [`Holds`] (carried things and held bodies) in addition to
/// [`Spots`].
///
/// Applies spot and hold releases/attaches, settles spot claims and hold requests in entity order,
/// invokes `on_body_held` for each newly held body `(body, holder)`, completes awaiting steps, and
/// sorts all emitted events in entity order.
pub fn settle_act_pass_with_holds<Ctx, Char, State, Val, Evt>(
    _routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    spots: &mut Spots,
    holds: &mut Holds,
    outbox: &mut ActOutbox<Evt>,
    claim_ended: &mut Vec<ClaimEnded>,
    hold_refused: &mut Vec<HoldRefused>,
    mut on_body_held: impl FnMut(Entity, Entity, &Spots, &Holds, &mut ActOutbox<Evt>),
    mut finish_awaiting: impl FnMut(&Spots, &Holds, &mut ActOutbox<Evt>),
) {
    for _ in 0..16 {
        apply_releases_and_attaches(spots, holds, outbox);
        let has_spots = !outbox.claims.is_empty();
        let has_holds = !outbox.hold_requests.is_empty();
        if !has_spots && !has_holds {
            break;
        }
        if has_spots {
            spots.settle(&mut outbox.claims, claim_ended);
        }
        let newly_held = if has_holds {
            holds.settle(&mut outbox.hold_requests, hold_refused)
        } else {
            Vec::new()
        };
        for (body, holder) in newly_held {
            on_body_held(body, holder, spots, holds, outbox);
        }
        finish_awaiting(spots, holds, outbox);
    }

    apply_releases_and_attaches(spots, holds, outbox);

    outbox.step_events.sort_by_key(|(entity, _)| *entity);
    outbox.ended.sort_by_key(|event| event.character);
    outbox.default_crossings.sort_by_key(|r| r.character);
    outbox.open_gates.sort_by_key(|r| r.character);
    outbox.noises.sort_by_key(|r| r.character);
}

fn apply_releases_and_attaches<Evt>(
    spots: &mut Spots,
    holds: &mut Holds,
    outbox: &mut ActOutbox<Evt>,
) {
    if !outbox.releases.is_empty() {
        outbox.releases.sort_unstable();
        outbox.releases.dedup();
        for &(who, spot) in &outbox.releases {
            spots.release(spot, who);
        }
        outbox.releases.clear();
    }
    if !outbox.hold_attaches.is_empty() {
        outbox.hold_attaches.sort_unstable();
        outbox.hold_attaches.dedup();
        for &(carrier, thing) in &outbox.hold_attaches {
            holds.attach_claimed(thing, carrier, &mut outbox.carry_commands);
        }
        outbox.hold_attaches.clear();
    }
    if !outbox.hold_releases.is_empty() {
        outbox
            .hold_releases
            .sort_by_key(|&(holder, target, _)| (holder, target));
        for &(holder, target, place) in &outbox.hold_releases {
            holds.release(
                target,
                holder,
                place,
                &mut outbox.carry_commands,
                &mut outbox.body_released,
            );
        }
        outbox.hold_releases.clear();
    }
}

/// Finish a single character's awaiting spot claim or hold (`PickUp`/`HoldBody`) step during
/// Phase 2 (`settle_act_pass_with_holds`).
pub fn finish_character_hold<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    let was_awaiting_hold = state
        .cursor
        .active
        .as_ref()
        .and_then(|a| a.frames.last())
        .and_then(|f| f.extra.as_deref())
        .is_some_and(|e| e.awaiting_hold);

    finish_character_claim(routines, input, state);

    if !was_awaiting_hold {
        return;
    }

    let Some(target) = state
        .cursor
        .active
        .as_mut()
        .and_then(|a| a.frames.last_mut())
        .and_then(|f| f.extra.as_deref_mut())
        .and_then(|e| {
            e.awaiting_hold = false;
            e.target_entity
        })
    else {
        return;
    };

    let granted = state
        .holds
        .is_some_and(|h| h.holder_of(target) == Some(input.character));
    if !granted {
        if let Some(leaf) = state
            .cursor
            .active
            .as_mut()
            .and_then(|a| a.frames.last_mut())
        {
            if let Some(ex) = leaf.extra.as_deref_mut() {
                ex.target_entity = None;
            }
            leaf.prune_extra();
            leaf.wants.route = None;
            leaf.wants.steering = None;
        }
        finish_leaf(routines, input, state, Ending::Failed(FailReason::Taken));
        if state.cursor.active.is_some() && state.cursor.exit.is_none() {
            step_active(routines, input, state);
        }
        sync_wants_and_hold(routines, state.cursor, state.wants);
        fill_doing(routines, input, state);
        return;
    }

    let Some(active_ref) = state.cursor.active.as_ref() else {
        return;
    };
    let step = resolve_step(routines, active_ref.routine, &active_ref.frames);
    let sub_depth = enclosing_subroutine_depth(routines, active_ref);
    let (complete_now, is_hold_body) = match &step.kind {
        StepKind::HoldBody { .. } => (true, true),
        StepKind::PickUp { arrival, .. } => {
            let arrived = (input.entity_place)(target)
                .is_some_and(|place| (input.position - place).length() <= *arrival);
            if arrived {
                state.outbox.hold_attaches.push((input.character, target));
                (true, false)
            } else {
                (false, false)
            }
        }
        _ => (false, false),
    };
    if complete_now {
        if let Some(active) = state.cursor.active.as_mut() {
            if let Some(leaf) = active.frames.last_mut() {
                if let Some(ex) = leaf.extra.as_deref_mut() {
                    ex.target_entity = None;
                }
                leaf.prune_extra();
            }
            let prev = if is_hold_body {
                active.set_held_body(sub_depth, target)
            } else {
                active.set_carried(sub_depth, target)
            };
            if let Some(prev) = prev
                && prev != target
            {
                state
                    .outbox
                    .hold_releases
                    .push((input.character, prev, input.position));
            }
        }
        finish_leaf(routines, input, state, Ending::Succeeded);
        if state.cursor.active.is_some() && state.cursor.exit.is_none() {
            step_active(routines, input, state);
        }
        sync_wants_and_hold(routines, state.cursor, state.wants);
        fill_doing(routines, input, state);
    }
}

/// Phase 2 of the act pass: apply releases, settle claim requests in entity order, complete or
/// fail any steps awaiting claim settlement (re-settling if Phase-2 completion immediately begins
/// another claiming step), and sort step/ended events in entity order.
pub fn settle_act_pass<Ctx, Char, State, Val, Evt>(
    _routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    spots: &mut Spots,
    outbox: &mut ActOutbox<Evt>,
    claim_ended: &mut Vec<ClaimEnded>,
    mut finish_awaiting: impl FnMut(&Spots, &mut ActOutbox<Evt>),
) {
    for _ in 0..16 {
        if !outbox.releases.is_empty() {
            outbox.releases.sort_unstable();
            outbox.releases.dedup();
            for &(who, spot) in &outbox.releases {
                spots.release(spot, who);
            }
            outbox.releases.clear();
        }
        if outbox.claims.is_empty() {
            break;
        }
        spots.settle(&mut outbox.claims, claim_ended);
        finish_awaiting(spots, outbox);
    }

    if !outbox.releases.is_empty() {
        outbox.releases.sort_unstable();
        outbox.releases.dedup();
        for &(who, spot) in &outbox.releases {
            spots.release(spot, who);
        }
        outbox.releases.clear();
    }

    outbox.step_events.sort_by_key(|(entity, _)| *entity);
    outbox.ended.sort_by_key(|event| event.character);
}

/// Finish a single character's awaiting claim step during Phase 2 (`settle_act_pass`).
pub fn finish_character_claim<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    let mut changed = finish_side_claims(routines, input, state);
    let awaiting = state
        .cursor
        .active
        .as_ref()
        .and_then(|a| a.frames.last())
        .is_some_and(|f| f.resolved.awaiting_claim);
    if !awaiting {
        if changed {
            sync_wants_and_hold(routines, state.cursor, state.wants);
            fill_doing(routines, input, state);
        }
        return;
    }
    let Some(active) = state.cursor.active.as_mut() else {
        return;
    };
    let Some(leaf) = active.frames.last_mut() else {
        return;
    };
    leaf.resolved.awaiting_claim = false;
    let Some(spot) = leaf.pending_spot else {
        return;
    };
    let granted = input.spots.holder(spot) == Some(input.character) && input.spots.is_open(spot);
    if !granted {
        leaf.pending_spot = None;
        finish_leaf(routines, input, state, Ending::Failed(FailReason::NoSpot));
        if state.cursor.active.is_some() && state.cursor.exit.is_none() {
            step_active(routines, input, state);
        }
        sync_wants_and_hold(routines, state.cursor, state.wants);
        fill_doing(routines, input, state);
        return;
    }

    let Some(active_ref) = state.cursor.active.as_ref() else {
        return;
    };
    let step = resolve_step(routines, active_ref.routine, &active_ref.frames);
    let complete_now = match &step.kind {
        StepKind::ClaimSpot { keep, .. } => Some(*keep),
        StepKind::ClaimAndGo { arrival, keep, .. } => {
            let arrived = input
                .spots
                .pose(spot)
                .is_some_and(|(place, _)| (input.position - place).length() <= *arrival);
            arrived.then_some(*keep)
        }
        _ => None,
    };
    if let Some(keep) = complete_now {
        if let Some(active) = state.cursor.active.as_mut() {
            if let Some(leaf) = active.frames.last_mut() {
                leaf.pending_spot = None;
            }
            if !keep {
                transfer_spot_with_routines(routines, active, input.character, spot, state.outbox);
            }
        }
        finish_leaf(routines, input, state, Ending::Succeeded);
        if state.cursor.active.is_some() && state.cursor.exit.is_none() {
            step_active(routines, input, state);
        }
        changed = true;
    }
    if changed {
        sync_wants_and_hold(routines, state.cursor, state.wants);
        fill_doing(routines, input, state);
    }
}

// --- Internal execution helpers ---

fn choice_differs<State, Val>(choice: &Choice, active: &ActiveRoutine<State, Val>) -> bool {
    choice.option.map(RoutineId::Option) != Some(active.routine)
        || !choice.about.same(&active.about)
}

fn begin_routine<State: Default, Val>(
    cursor: &mut Cursor<State, Val>,
    routine: RoutineId,
    about: About,
    value: Val,
    tick: u64,
    rule_started: bool,
) {
    cursor.active = Some(ActiveRoutine {
        routine,
        about,
        started_tick: tick,
        rule_started,
        target_forgotten: false,
        held_spot: None,
        carried: None,
        held_body: None,
        value,
        frames: vec![FrameState::new(0, tick)],
    });
}

fn side_holds_choice<Ctx, Char, State, Val, Evt>(
    side_root: &Step<Ctx, Char, State, Val, Evt>,
    side: &SideStack<State>,
) -> bool {
    if side.ended {
        return false;
    }
    for depth in 0..side.frames.len() {
        let step = resolve_step_from(side_root, &side.frames[..=depth]);
        if step.hold_choice {
            return true;
        }
        if let StepKind::Alongside { side: nested, .. } = &step.kind
            && let Some(nested_stack) = &side.frames[depth].side
            && side_holds_choice(nested, nested_stack)
        {
            return true;
        }
    }
    false
}

fn sync_wants_and_hold<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    cursor: &mut Cursor<State, Val>,
    wants: &mut CharacterWants,
) {
    if let Some(exit) = &cursor.exit {
        wants.step = exit_wants(exit.activity);
        cursor.step_holding_choice = false;
        return;
    }
    let Some(active) = &cursor.active else {
        wants.step = WantSet::default();
        cursor.step_holding_choice = false;
        return;
    };
    wants.step = active.merged_wants();
    let mut holding = active.crossing_holds_choice();
    if !holding {
        for depth in 0..active.frames.len() {
            let step = resolve_step_at(routines, active.routine, &active.frames, depth);
            if step.hold_choice {
                holding = true;
                break;
            }
            if let StepKind::Alongside { side: nested, .. } = &step.kind
                && let Some(nested_stack) = &active.frames[depth].side
                && side_holds_choice(nested, nested_stack)
            {
                holding = true;
                break;
            }
        }
    }
    cursor.step_holding_choice = holding;
}

fn step_active<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) where
    State: Default,
    Val: Default,
{
    let routine_timed_out = state.cursor.active.as_ref().is_some_and(|active| {
        routines
            .get(active.routine)
            .and_then(|r| r.time_limit)
            .is_some_and(|limit| input.tick.saturating_sub(active.started_tick) > limit)
    });
    if routine_timed_out {
        let exit = end_whole_routine(routines, input, state, Ending::TimedOut, true);
        if let Some(exit) = exit {
            begin_exit(
                state.cursor,
                state.wants,
                exit,
                input.tick,
                AfterExit::StartNext,
            );
        }
        return;
    }

    let lost_depth = state.cursor.active.as_ref().and_then(|active| {
        if let Some(spot) = active.held_spot
            && (input.spots.holder(spot) != Some(input.character) || !input.spots.is_open(spot))
        {
            return Some(None);
        }
        for (depth, frame) in active.frames.iter().enumerate() {
            if let Some(spot) = frame.held_spot
                && (input.spots.holder(spot) != Some(input.character) || !input.spots.is_open(spot))
            {
                return Some(Some(depth));
            }
        }
        None
    });
    if let Some(lost) = lost_depth {
        match lost {
            None => {
                let exit = end_whole_routine(
                    routines,
                    input,
                    state,
                    Ending::Failed(FailReason::SpotLost),
                    true,
                );
                if let Some(exit) = exit {
                    begin_exit(
                        state.cursor,
                        state.wants,
                        exit,
                        input.tick,
                        AfterExit::StartNext,
                    );
                }
                return;
            }
            Some(depth) => {
                interrupt_below(routines, input, state, depth);
                if let Some(active) = state.cursor.active.as_mut() {
                    active.frames[depth].held_spot = None;
                }
                finish_leaf(routines, input, state, Ending::Failed(FailReason::SpotLost));
                return;
            }
        }
    }

    for _ in 0..32 {
        if state.cursor.active.is_none() || state.cursor.exit.is_some() {
            break;
        }
        if !descend_to_leaf(routines, input, state) {
            break;
        }
        run_side_steps(routines, input, state);
        match run_leaf_step(routines, input, state) {
            LeafTick::Running => break,
            LeafTick::Ended(ending) => finish_leaf(routines, input, state, ending),
        }
    }
}

fn descend_to_leaf<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) -> bool
where
    State: Default,
    Val: Default,
{
    loop {
        let Some(active) = state.cursor.active.as_ref() else {
            return false;
        };
        if active.frames.is_empty() {
            return false;
        }
        let mut timed_out_depth = None;
        for depth in 0..active.frames.len() {
            let step = resolve_step_at(routines, active.routine, &active.frames, depth);
            let frame = &active.frames[depth];
            if frame.begun
                && let Some(limit) = step.time_limit
                && input.tick.saturating_sub(frame.started_tick) > limit
            {
                timed_out_depth = Some(depth);
                break;
            }
        }
        if let Some(depth) = timed_out_depth {
            interrupt_below(routines, input, state, depth);
            finish_leaf(routines, input, state, Ending::TimedOut);
            if state.cursor.active.is_none() || state.cursor.exit.is_some() {
                return false;
            }
            continue;
        }

        let active = state.cursor.active.as_mut().expect("active");
        let depth = active.frames.len() - 1;
        let step = resolve_step_at(routines, active.routine, &active.frames, depth);
        match &step.kind {
            StepKind::SubRoutine { steps, repeat } => {
                let frame = &mut active.frames[depth];
                if !frame.begun {
                    frame.begun = true;
                    frame.started_tick = input.tick;
                }
                if let Some(fail_tick) = frame.waiting_think_after_fail {
                    if state.cursor.last_think_tick <= fail_tick {
                        return false;
                    }
                    frame.waiting_think_after_fail = None;
                }
                if matches!(repeat, Repeat::Times(0)) || steps.is_empty() {
                    finish_leaf(routines, input, state, Ending::Succeeded);
                    continue;
                }
                active.frames.push(FrameState::new(0, input.tick));
            }
            StepKind::FirstThatCan { alternatives } => {
                let frame = &mut active.frames[depth];
                if !frame.begun {
                    frame.begun = true;
                    frame.started_tick = input.tick;
                }
                if alternatives.is_empty() {
                    finish_leaf(routines, input, state, Ending::Failed(FailReason::NoWay));
                    continue;
                }
                active.frames.push(FrameState::new(0, input.tick));
            }
            StepKind::Alongside { .. } => {
                let frame = &mut active.frames[depth];
                if !frame.begun {
                    frame.begun = true;
                    frame.started_tick = input.tick;
                    frame.side = Some(Box::new(SideStack {
                        frames: vec![FrameState::new(0, input.tick)],
                        ended: false,
                    }));
                }
                active.frames.push(FrameState::new(0, input.tick));
            }
            _ => return true,
        }
    }
}

