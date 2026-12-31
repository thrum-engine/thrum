//! Leaf-step execution, routine completion and status reporting.

use super::super::claims::{
    is_spot_tracked_in_active, release_frame_owned_holds, release_pending_hold,
    release_pending_spot,
};
use super::super::context::{
    ActInput, ActState, LeafTick, about_place, call_ending_fn, effective_carried,
    effective_held_body, ending_context, make_view, resolve_told_target,
};
use super::super::crossing::{CrossingTick, close_crossing_if_active, step_crossing_or_gate};
use super::super::cursor::{ActiveRoutine, AfterExit, CrossingKind, Cursor, ExitState, FrameState};
use super::super::lookup::{resolve_step, resolve_step_at, resolve_step_by_slots};
use super::super::outbox::{ActOutbox, NoiseRequest, RoutineEnded};
use super::super::record::{ActiveStepRecord, EndedRecord, ExitRecord, RunningRecord};
use super::super::side::close_side_if_active;
use super::super::steps::{run_asleep_until, run_move_or_claim_leaf, run_wait_until_moment};
use super::super::types::{
    CustomStepCtx, Ending, ExitActivity, Repeat, RoutineFailure, RoutineId, RoutineSet, Step,
    StepKind, StepOutcome,
};
use super::super::wants::{ActivityId, CharacterWants, WantSet};
use crate::math::n;
use crate::{
    About, DayClock, Entity, Holds, Memory, SpotRef, SteeringWant, Wake, Want, decide_mover,
};

pub(super) fn exit_wants(activity: ActivityId) -> WantSet {
    WantSet {
        activity: Some(activity),
        steering: Some(SteeringWant::new(Want::Stop)),
        ..WantSet::default()
    }
}

pub(super) fn begin_exit<State, Val>(
    cursor: &mut Cursor<State, Val>,
    wants: &mut CharacterWants,
    exit: ExitActivity,
    tick: u64,
    after: AfterExit,
) {
    if exit.ticks == 0 {
        return;
    }
    cursor.exit = Some(ExitState {
        activity: exit.activity,
        remaining_ticks: exit.ticks - 1,
        total_ticks: exit.ticks,
        started_tick: tick,
        after,
    });
    wants.step = exit_wants(exit.activity);
    cursor.step_holding_choice = false;
}

pub(super) fn run_leaf_step<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) -> LeafTick
where
    State: Default,
    Val: Default,
{
    let (leaf_idx, first_tick, started_tick, timed_out, moves_body, is_route_step) = {
        let active = state.cursor.active.as_mut().expect("active");
        let step = resolve_step(routines, active.routine, &active.frames);
        let leaf_idx = active.frames.len() - 1;
        let first_tick = !active.frames[leaf_idx].begun;
        if first_tick {
            active.frames[leaf_idx].begun = true;
            active.frames[leaf_idx].started_tick = input.tick;
        }
        let started_tick = active.frames[leaf_idx].started_tick;
        let timed_out = step
            .time_limit
            .is_some_and(|limit| input.tick.saturating_sub(started_tick) > limit);
        let is_route_step = matches!(
            step.kind,
            StepKind::GoTo { .. } | StepKind::ClaimAndGo { .. } | StepKind::Pursue { .. }
        );
        (
            leaf_idx,
            first_tick,
            started_tick,
            timed_out,
            step.moves_body,
            is_route_step,
        )
    };

    if timed_out {
        return LeafTick::Ended(Ending::TimedOut);
    }

    if moves_body {
        let active = state.cursor.active.as_mut().expect("active");
        active.frames[leaf_idx].wants.steering = Some(SteeringWant::new(Want::MovedByGame));
    }

    // For route-following steps, check and step any active crossing or gate before normal walking.
    // On `ClaimAndGo`'s first tick, let claim happen first unless a crossing is already active.
    if is_route_step {
        let is_claim_first = first_tick && {
            let active = state.cursor.active.as_ref().expect("active");
            let step = resolve_step(routines, active.routine, &active.frames);
            matches!(step.kind, StepKind::ClaimAndGo { .. })
        };
        if !is_claim_first {
            match step_crossing_or_gate(routines, leaf_idx, input, state) {
                CrossingTick::CarryOn => {}
                CrossingTick::Running => return LeafTick::Running,
                CrossingTick::Failed(reason) => return LeafTick::Ended(Ending::Failed(reason)),
            }
        }
    }

    let holds = state.holds;
    let active = state.cursor.active.as_mut().expect("active");
    let step = resolve_step(routines, active.routine, &active.frames);

    match &step.kind {
        StepKind::GoTo { .. }
        | StepKind::ClaimSpot { .. }
        | StepKind::ClaimAndGo { .. }
        | StepKind::Pursue { .. }
        | StepKind::PickUp { .. }
        | StepKind::PutDown { .. }
        | StepKind::HoldBody { .. }
        | StepKind::LetGo => run_move_or_claim_leaf(
            routines,
            step,
            active,
            (leaf_idx, first_tick),
            (input, holds, state.memory.as_deref()),
            state.outbox,
        ),
        StepKind::ForgetTarget => {
            if let About::Percept { id, place } = active.about {
                if let Some(mem) = state.memory.as_deref_mut() {
                    let last_place = mem.by_id(id).map_or(place, |p| p.place);
                    active.about = About::Percept {
                        id,
                        place: last_place,
                    };
                    if let Some(ch) = state.choice.as_deref_mut()
                        && ch.about.same(&active.about)
                    {
                        ch.about = active.about;
                    }
                    mem.forget_id(id);
                }
                active.target_forgotten = true;
            }
            LeafTick::Ended(Ending::Succeeded)
        }
        StepKind::Custom { run, .. } => {
            let spot = active.effective_spot();
            let spot_place = spot.and_then(|s| input.spots.pose(s).map(|(p, _)| p));
            let about_pos = about_place(active.about, input, state.memory.as_deref());
            let carried = effective_carried(Some(active), holds, input.character);
            let held_body = effective_held_body(Some(active), holds, input.character);
            let ticks_since = active.frames[leaf_idx]
                .last_run_tick
                .map_or(0, |last| input.tick.saturating_sub(last));
            active.frames[leaf_idx].last_run_tick = Some(input.tick);
            let about = active.about;
            let leaf = &mut active.frames[leaf_idx];
            let mut ctx = CustomStepCtx {
                character: input.character,
                tick: input.tick,
                started_tick,
                dt: input.dt,
                about,
                about_place: about_pos,
                spot,
                spot_place,
                carried,
                held_body,
                link: None,
                gate: None,
                world: input.world,
                seed: input.seed,
                character_data: state.char_data,
                routine_value: &mut active.value,
                wants: &mut leaf.wants,
                events: &mut state.outbox.step_events,
            };
            match run(&mut ctx, &mut leaf.step_state, ticks_since) {
                StepOutcome::Running => LeafTick::Running,
                StepOutcome::Succeeded => LeafTick::Ended(Ending::Succeeded),
                StepOutcome::Failed(reason) => LeafTick::Ended(Ending::Failed(reason)),
            }
        }
        StepKind::LeaveSpot => {
            let enclosing_sub = (0..active.frames.len().saturating_sub(1)).rev().find(|&d| {
                let s = resolve_step_at(routines, active.routine, &active.frames, d);
                matches!(s.kind, StepKind::SubRoutine { .. })
            });
            let released = match enclosing_sub {
                Some(d) => active.frames[d].held_spot.take(),
                None => active.held_spot.take(),
            };
            if let Some(s) = released {
                state.outbox.releases.push((input.character, s));
            } else {
                for s in input.spots.held_by(input.character) {
                    if !is_spot_tracked_in_active(active, s) {
                        state.outbox.releases.push((input.character, s));
                    }
                }
            }
            LeafTick::Ended(Ending::Succeeded)
        }
        _ => run_simple_leaf(
            step,
            active,
            (leaf_idx, first_tick),
            input,
            (holds, state.memory.as_deref(), state.day_clock),
            state.outbox,
        ),
    }
}

pub(super) fn run_simple_leaf<Ctx, Char, State, Val, Evt>(
    step: &Step<Ctx, Char, State, Val, Evt>,
    active: &mut ActiveRoutine<State, Val>,
    leaf_info: (usize, bool),
    input: &ActInput<'_, Ctx>,
    ctx: (Option<&Holds>, Option<&Memory>, Option<&DayClock>),
    outbox: &mut ActOutbox<Evt>,
) -> LeafTick {
    let (leaf_idx, first_tick) = leaf_info;
    let (holds, memory, _day_clock) = ctx;
    let started_tick = active.frames[leaf_idx].started_tick;
    match &step.kind {
        StepKind::Wait { duration } => {
            if first_tick {
                let view = make_view(input, active, holds, memory, started_tick);
                active.frames[leaf_idx].resolved.duration = Some(duration.resolve(&view));
            }
            if input.tick.saturating_sub(started_tick)
                >= active.frames[leaf_idx].resolved.duration.unwrap_or(0)
            {
                LeafTick::Ended(Ending::Succeeded)
            } else {
                LeafTick::Running
            }
        }
        StepKind::WaitUntilMoment { moment } => {
            run_wait_until_moment(moment, active, leaf_info, input, ctx)
        }
        StepKind::AsleepUntil { until } => {
            run_asleep_until(until, active, leaf_info, input, ctx, outbox)
        }
        StepKind::ActivityFor { activity, duration } => {
            if first_tick {
                let (act, dur) = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    (activity.resolve(&view), duration.resolve(&view))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.activity = Some(act);
                leaf.resolved.duration = Some(dur);
                leaf.wants.activity = Some(act);
            }
            if input.tick.saturating_sub(started_tick)
                >= active.frames[leaf_idx].resolved.duration.unwrap_or(0)
            {
                LeafTick::Ended(Ending::Succeeded)
            } else {
                LeafTick::Running
            }
        }
        StepKind::ActivityUntil { activity, until } => {
            if first_tick {
                let act = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    activity.resolve(&view)
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.activity = Some(act);
                leaf.wants.activity = Some(act);
            }
            let view = make_view(input, active, holds, memory, started_tick);
            if until(&view) {
                LeafTick::Ended(Ending::Succeeded)
            } else {
                LeafTick::Running
            }
        }
        StepKind::Stance { stance, duration } => {
            if first_tick {
                let (s, dur) = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    (stance.resolve(&view), duration.map(|d| d.resolve(&view)))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.stance = Some(s);
                leaf.resolved.duration = dur;
                leaf.wants.stance = Some(s);
            }
            duration_done(
                active.frames[leaf_idx].resolved.duration,
                input.tick,
                started_tick,
            )
        }
        StepKind::Look { target, duration } => {
            if first_tick {
                let (t, dur) = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    (target.resolve(&view), duration.map(|d| d.resolve(&view)))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.look = Some(t);
                leaf.resolved.duration = dur;
                leaf.wants.look = Some(t);
            }
            duration_done(
                active.frames[leaf_idx].resolved.duration,
                input.tick,
                started_tick,
            )
        }
        StepKind::Gesture { gesture, duration } => {
            if first_tick {
                let (g, dur) = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    (gesture.resolve(&view), duration.map(|d| d.resolve(&view)))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.gesture = Some(g);
                leaf.resolved.duration = dur;
                leaf.wants.gesture = Some(g);
            }
            duration_done(
                active.frames[leaf_idx].resolved.duration,
                input.tick,
                started_tick,
            )
        }
        StepKind::Reach { target, duration } => {
            if first_tick {
                let (t, dur) = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    (target.resolve(&view), duration.map(|d| d.resolve(&view)))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.reach = Some(t);
                leaf.resolved.duration = dur;
                leaf.wants.reach = Some(t);
            }
            duration_done(
                active.frames[leaf_idx].resolved.duration,
                input.tick,
                started_tick,
            )
        }
        StepKind::Support { support, duration } => {
            if first_tick {
                let (s, dur) = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    (support.resolve(&view), duration.map(|d| d.resolve(&view)))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.support = Some(s);
                leaf.resolved.duration = dur;
                leaf.wants.support = Some(s);
            }
            duration_done(
                active.frames[leaf_idx].resolved.duration,
                input.tick,
                started_tick,
            )
        }
        StepKind::Noise {
            kind,
            radius,
            tell_target,
        } => {
            let telling = if *tell_target {
                resolve_told_target(active.about, memory)
            } else {
                None
            };
            outbox.noises.push(NoiseRequest {
                character: input.character,
                kind: *kind,
                radius: *radius,
                place: input.position,
                telling,
            });
            LeafTick::Ended(Ending::Succeeded)
        }
        StepKind::Steer { want, pace, until } => {
            if first_tick {
                let rp = {
                    let view = make_view(input, active, holds, memory, started_tick);
                    pace.map(|p| p.resolve(&view))
                };
                let leaf = &mut active.frames[leaf_idx];
                leaf.resolved.pace = rp;
                leaf.wants.steering = Some(SteeringWant {
                    want: *want,
                    pace: rp,
                });
            }
            let view = make_view(input, active, holds, memory, started_tick);
            if until(&view) {
                LeafTick::Ended(Ending::Succeeded)
            } else {
                LeafTick::Running
            }
        }
        StepKind::SendEvent { make } => {
            let view = make_view(input, active, holds, memory, started_tick);
            if let Some(event) = make(&view) {
                outbox.step_events.push((input.character, event));
            }
            LeafTick::Ended(Ending::Succeeded)
        }
        _ => unreachable!("handled by caller"),
    }
}

pub(super) fn duration_done(duration: Option<u64>, tick: u64, started_tick: u64) -> LeafTick {
    match duration {
        Some(dur) if tick.saturating_sub(started_tick) >= dur => LeafTick::Ended(Ending::Succeeded),
        _ => LeafTick::Running,
    }
}

pub(super) fn finish_leaf<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
    mut ending: Ending,
) where
    State: Default,
    Val: Default,
{
    let mut leaf_exit = None;
    let mut failing_step_index = 0_u16;
    let mut failing_step_name = "";

    loop {
        let Some(active) = state.cursor.active.as_mut() else {
            return;
        };
        let Some(mut frame) = active.frames.pop() else {
            return;
        };
        let mut path: Vec<u16> = active.frames.iter().map(|f| f.step_slot).collect();
        path.push(frame.step_slot);
        let step = resolve_step_by_slots(routines, active.routine, &path);
        if failing_step_name.is_empty() {
            failing_step_index = step.index;
            failing_step_name = step.name;
            leaf_exit = match ending {
                Ending::Interrupted => step.interrupt_exit.or(step.exit),
                _ => step.exit,
            };
        }

        if ending != Ending::Succeeded {
            release_pending_spot(&frame, input.character, state.outbox);
            release_pending_hold(&frame, input.character, input.position, state.outbox);
        }
        if let Some(spot) = frame.held_spot {
            state.outbox.releases.push((input.character, spot));
        }
        release_frame_owned_holds(&mut frame, input.character, input.position, state.outbox);

        let ectx = ending_context(active, input, state.holds, state.memory.as_deref());
        let mut value = std::mem::take(&mut active.value);
        close_side_if_active(step, &frame, input, &ectx, &mut value, state);
        if frame.crossing().is_some() {
            close_crossing_if_active(routines, &frame, &ectx, input, &mut value, state);
        }
        call_ending_fn(
            step,
            &frame,
            ending,
            input,
            &ectx,
            (&mut value, state.char_data, state.outbox),
        );
        let active = state.cursor.active.as_mut().expect("active");
        active.value = value;

        if let Some(d) = state.doing.as_deref_mut() {
            d.push_step(EndedRecord {
                name: step.name,
                at_step: None,
                ending,
                tick: input.tick,
            });
        }

        if active.frames.is_empty() {
            finish_root_routine(
                routines,
                input,
                state,
                (
                    frame.step_slot,
                    ending,
                    failing_step_index,
                    failing_step_name,
                    leaf_exit,
                ),
            );
            return;
        }

        let parent_depth = active.frames.len() - 1;
        let parent_step = resolve_step_at(routines, active.routine, &active.frames, parent_depth);
        match &parent_step.kind {
            StepKind::SubRoutine { steps, repeat } => {
                if ending == Ending::Succeeded {
                    let next_slot = frame.step_slot + 1;
                    if usize::from(next_slot) < steps.len() {
                        active.frames.push(FrameState::new(next_slot, input.tick));
                        if let Some(exit) = leaf_exit {
                            begin_exit(
                                state.cursor,
                                state.wants,
                                exit,
                                input.tick,
                                AfterExit::ContinueRoutine,
                            );
                        }
                        return;
                    }
                    if let Some(s) = active.frames[parent_depth].held_spot.take() {
                        state.outbox.releases.push((input.character, s));
                    }
                    release_frame_owned_holds(
                        &mut active.frames[parent_depth],
                        input.character,
                        input.position,
                        state.outbox,
                    );
                    active.frames[parent_depth].repeats_done += 1;
                    let repeats_done = active.frames[parent_depth].repeats_done;
                    let keep_repeating = match *repeat {
                        Repeat::Times(total) => repeats_done < total,
                        Repeat::UntilFails | Repeat::Forever => true,
                    };
                    if keep_repeating {
                        active.frames.push(FrameState::new(0, input.tick));
                        if let Some(exit) = leaf_exit {
                            begin_exit(
                                state.cursor,
                                state.wants,
                                exit,
                                input.tick,
                                AfterExit::ContinueRoutine,
                            );
                        }
                        return;
                    }
                } else {
                    if let Some(s) = active.frames[parent_depth].held_spot.take() {
                        state.outbox.releases.push((input.character, s));
                    }
                    release_frame_owned_holds(
                        &mut active.frames[parent_depth],
                        input.character,
                        input.position,
                        state.outbox,
                    );
                    match *repeat {
                        Repeat::Times(_) => {}
                        Repeat::UntilFails => ending = Ending::Succeeded,
                        Repeat::Forever => {
                            if let Some(d) = state.doing.as_deref_mut() {
                                d.push_routine(EndedRecord {
                                    name: parent_step.name,
                                    at_step: Some(failing_step_name),
                                    ending,
                                    tick: input.tick,
                                });
                            }
                            active.frames[parent_depth].waiting_think_after_fail = Some(input.tick);
                            if let Some(exit) = leaf_exit {
                                begin_exit(
                                    state.cursor,
                                    state.wants,
                                    exit,
                                    input.tick,
                                    AfterExit::ContinueRoutine,
                                );
                            }
                            return;
                        }
                    }
                }
            }
            StepKind::FirstThatCan { alternatives } => {
                if ending != Ending::Succeeded {
                    let next_alt = frame.step_slot + 1;
                    if usize::from(next_alt) < alternatives.len() {
                        active.frames.push(FrameState::new(next_alt, input.tick));
                        if let Some(exit) = leaf_exit {
                            begin_exit(
                                state.cursor,
                                state.wants,
                                exit,
                                input.tick,
                                AfterExit::ContinueRoutine,
                            );
                        }
                        return;
                    }
                }
            }
            StepKind::Alongside { .. } => {}
            _ => unreachable!("parent must be a container"),
        }
    }
}

pub(super) fn finish_root_routine<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
    info: (u16, Ending, u16, &'static str, Option<ExitActivity>),
) where
    State: Default,
{
    let (step_slot, ending, failing_step_index, failing_step_name, leaf_exit) = info;
    let active = state.cursor.active.as_mut().expect("active");
    let routine = routines.get(active.routine).expect("declared routine");
    if ending == Ending::Succeeded {
        let next_slot = step_slot + 1;
        if usize::from(next_slot) < routine.steps.len() {
            active.frames.push(FrameState::new(next_slot, input.tick));
            if let Some(exit) = leaf_exit {
                begin_exit(
                    state.cursor,
                    state.wants,
                    exit,
                    input.tick,
                    AfterExit::ContinueRoutine,
                );
            }
            return;
        }
    }
    let held_spot = active.held_spot.take();
    if let Some(s) = held_spot {
        state.outbox.releases.push((input.character, s));
    }
    let carried = active.carried.take();
    if let Some(c) = carried {
        state
            .outbox
            .hold_releases
            .push((input.character, c, input.position));
    }
    let held_body = active.held_body.take();
    if let Some(b) = held_body {
        state
            .outbox
            .hold_releases
            .push((input.character, b, input.position));
    }
    let finished = state.cursor.active.take().expect("active");
    emit_routine_ended(
        routines,
        input,
        &finished,
        (
            ending,
            failing_step_index,
            failing_step_name,
            held_spot,
            carried,
            held_body,
        ),
        state,
        true,
    );
    if let Some(exit) = leaf_exit {
        begin_exit(
            state.cursor,
            state.wants,
            exit,
            input.tick,
            AfterExit::StartNext,
        );
    }
}

pub(super) fn interrupt_below<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
    keep_depth: usize,
) where
    Val: Default,
{
    loop {
        let len = state.cursor.active.as_ref().map_or(0, |a| a.frames.len());
        if len <= keep_depth + 1 {
            return;
        }
        let active = state.cursor.active.as_mut().expect("active");
        let mut frame = active.frames.pop().expect("frame");
        let mut path: Vec<u16> = active.frames.iter().map(|f| f.step_slot).collect();
        path.push(frame.step_slot);
        let step = resolve_step_by_slots(routines, active.routine, &path);
        release_pending_spot(&frame, input.character, state.outbox);
        release_pending_hold(&frame, input.character, input.position, state.outbox);
        if let Some(s) = frame.held_spot {
            state.outbox.releases.push((input.character, s));
        }
        release_frame_owned_holds(&mut frame, input.character, input.position, state.outbox);
        let ectx = ending_context(active, input, state.holds, state.memory.as_deref());
        let mut value = std::mem::take(&mut active.value);
        close_side_if_active(step, &frame, input, &ectx, &mut value, state);
        if frame.crossing().is_some() {
            close_crossing_if_active(routines, &frame, &ectx, input, &mut value, state);
        }
        if frame.begun {
            call_ending_fn(
                step,
                &frame,
                Ending::Interrupted,
                input,
                &ectx,
                (&mut value, state.char_data, state.outbox),
            );
            if let Some(d) = state.doing.as_deref_mut() {
                d.push_step(EndedRecord {
                    name: step.name,
                    at_step: None,
                    ending: Ending::Interrupted,
                    tick: input.tick,
                });
            }
        }
        state.cursor.active.as_mut().expect("active").value = value;
    }
}

pub(super) fn end_whole_routine<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
    ending: Ending,
    notify_choice: bool,
) -> Option<ExitActivity>
where
    Val: Default,
{
    let mut finished = state.cursor.active.take()?;
    let mut leaf_exit = None;
    let mut leaf_step_index = 0_u16;
    let mut leaf_step_name = "";
    let held_spot = finished.effective_spot();
    let carried = finished.effective_carried();
    let held_body = finished.effective_held_body();

    while let Some(mut frame) = finished.frames.pop() {
        let mut path: Vec<u16> = finished.frames.iter().map(|f| f.step_slot).collect();
        path.push(frame.step_slot);
        let step = resolve_step_by_slots(routines, finished.routine, &path);
        if leaf_step_name.is_empty() {
            leaf_step_index = step.index;
            leaf_step_name = step.name;
            leaf_exit = match ending {
                Ending::Interrupted => step.interrupt_exit.or(step.exit),
                _ => step.exit,
            };
        }
        release_pending_spot(&frame, input.character, state.outbox);
        release_pending_hold(&frame, input.character, input.position, state.outbox);
        if let Some(s) = frame.held_spot {
            state.outbox.releases.push((input.character, s));
        }
        release_frame_owned_holds(&mut frame, input.character, input.position, state.outbox);
        let ectx = ending_context(&finished, input, state.holds, state.memory.as_deref());
        close_side_if_active(step, &frame, input, &ectx, &mut finished.value, state);
        if frame.crossing().is_some() {
            close_crossing_if_active(routines, &frame, &ectx, input, &mut finished.value, state);
        }
        if frame.begun {
            call_ending_fn(
                step,
                &frame,
                ending,
                input,
                &ectx,
                (&mut finished.value, state.char_data, state.outbox),
            );
            if let Some(d) = state.doing.as_deref_mut() {
                d.push_step(EndedRecord {
                    name: step.name,
                    at_step: None,
                    ending,
                    tick: input.tick,
                });
            }
        }
    }
    if let Some(s) = finished.held_spot.take() {
        state.outbox.releases.push((input.character, s));
    }
    if let Some(c) = finished.carried.take() {
        state
            .outbox
            .hold_releases
            .push((input.character, c, input.position));
    }
    if let Some(b) = finished.held_body.take() {
        state
            .outbox
            .hold_releases
            .push((input.character, b, input.position));
    }

    emit_routine_ended(
        routines,
        input,
        &finished,
        (
            ending,
            leaf_step_index,
            leaf_step_name,
            held_spot,
            carried,
            held_body,
        ),
        state,
        notify_choice,
    );
    leaf_exit
}

pub(super) fn emit_routine_ended<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    finished: &ActiveRoutine<State, Val>,
    info: (
        Ending,
        u16,
        &'static str,
        Option<SpotRef>,
        Option<Entity>,
        Option<Entity>,
    ),
    state: &mut ActState<'_, Char, State, Val, Evt>,
    notify_choice: bool,
) {
    let (ending, step_index, step_name, held_spot, carried, held_body) = info;
    let at_step = match ending {
        Ending::Succeeded => None,
        Ending::Failed(_) | Ending::TimedOut | Ending::Interrupted => Some(step_name),
    };
    state.outbox.ended.push(RoutineEnded {
        character: input.character,
        routine: finished.routine,
        ending,
        step: at_step,
        about: finished.about,
        about_place: about_place(finished.about, input, state.memory.as_deref()),
        held_spot,
        carried,
        held_body,
    });
    if let Some(d) = state.doing.as_deref_mut() {
        d.push_routine(EndedRecord {
            name: routines.routine_name(finished.routine),
            at_step,
            ending,
            tick: input.tick,
        });
    }
    if notify_choice && ending != Ending::Interrupted {
        if let Some(ch) = state.choice.as_deref_mut() {
            if finished.rule_started {
                ch.wake = Some(Wake::LetGo);
            } else {
                ch.done();
            }
        }
        match ending {
            Ending::Succeeded => state.cursor.last_failure = None,
            Ending::Failed(reason) => {
                if let RoutineId::Option(option) = finished.routine {
                    state.cursor.last_failure = Some(RoutineFailure {
                        option,
                        step_index,
                        reason: Some(reason),
                        timed_out: false,
                        tick: input.tick,
                    });
                }
            }
            Ending::TimedOut => {
                if let RoutineId::Option(option) = finished.routine {
                    state.cursor.last_failure = Some(RoutineFailure {
                        option,
                        step_index,
                        reason: None,
                        timed_out: true,
                        tick: input.tick,
                    });
                }
            }
            Ending::Interrupted => {}
        }
    }
}

pub(super) fn fill_doing<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
) {
    let Some(doing) = state.doing.as_deref_mut() else {
        return;
    };
    let cursor = &*state.cursor;
    doing.character = input.character;
    doing.tick = input.tick;
    let held_by = state.holds.and_then(|h| h.body_held_by(input.character));
    let mover = decide_mover(state.base_mover, state.wants.steering(), held_by);
    doing.mover = Some(mover.host_report());
    let to_secs = |ticks: u64| {
        let t = i32::try_from(ticks).unwrap_or(i32::MAX);
        n(t) * input.dt
    };
    let next_routine = cursor
        .pending_start
        .as_ref()
        .map(|p| routines.routine_name(p.routine))
        .or_else(|| {
            state
                .choice
                .as_deref()
                .and_then(|ch| ch.option)
                .map(|opt| routines.routine_name(RoutineId::Option(opt)))
                .filter(|&name| name != "?")
        });
    doing.exit = cursor.exit.map(|e| ExitRecord {
        activity: e.activity,
        elapsed_ticks: e.total_ticks.saturating_sub(e.remaining_ticks),
        total_ticks: e.total_ticks,
        next_routine: if e.after == AfterExit::StartNext {
            next_routine
        } else {
            None
        },
    });
    let carried = effective_carried(cursor.active.as_ref(), state.holds, input.character);
    let held_body = effective_held_body(cursor.active.as_ref(), state.holds, input.character);
    doing.running = cursor.active.as_ref().map(|active| {
        let routine = routines.get(active.routine).expect("declared routine");
        let mut steps = Vec::with_capacity(active.frames.len());
        let mut side = None;
        let mut crossing_name = None;
        let mut crossing_holds_choice = false;
        for (depth, frame) in active.frames.iter().enumerate() {
            let step = resolve_step_at(routines, active.routine, &active.frames, depth);
            let elapsed_ticks = input.tick.saturating_sub(frame.started_tick);
            let limit_ticks = step.time_limit.or(frame.resolved.duration);
            let repeat = match &step.kind {
                StepKind::SubRoutine { repeat, .. } => match *repeat {
                    Repeat::Times(total) if total > 1 => {
                        Some((frame.repeats_done + 1, Some(total)))
                    }
                    Repeat::UntilFails | Repeat::Forever => Some((frame.repeats_done + 1, None)),
                    Repeat::Times(_) => None,
                },
                _ => None,
            };
            steps.push(ActiveStepRecord {
                name: step.name,
                elapsed_ticks,
                elapsed_seconds: to_secs(elapsed_ticks),
                limit_ticks,
                limit_seconds: limit_ticks.map(to_secs),
                holding_choice: step.hold_choice,
                repeat,
            });
            if let Some(cr) = frame.crossing() {
                crossing_name = Some(match cr.routine_id {
                    Some(id) => routines.routine_name(id),
                    None => match cr.kind {
                        CrossingKind::DefaultLink(_) => "default crossing",
                        CrossingKind::DefaultGate(_) => "waiting for gate",
                        _ => "crossing",
                    },
                });
                crossing_holds_choice = cr.holds_choice();
            }
            if let Some(s) = &frame.side
                && !s.ended
                && let StepKind::Alongside {
                    side: side_root, ..
                } = &step.kind
                && let Some(sf) = s.frames.first()
            {
                let se = input.tick.saturating_sub(sf.started_tick);
                let sl = side_root.time_limit.or(sf.resolved.duration);
                side = Some(ActiveStepRecord {
                    name: side_root.name,
                    elapsed_ticks: se,
                    elapsed_seconds: to_secs(se),
                    limit_ticks: sl,
                    limit_seconds: sl.map(to_secs),
                    holding_choice: side_root.hold_choice,
                    repeat: None,
                });
            }
        }
        let held_spot = active.effective_spot().or_else(|| {
            active
                .frames
                .last()
                .and_then(|f| f.pending_spot)
                .filter(|&s| input.spots.holder(s) == Some(input.character))
        });
        let routine_elapsed = input.tick.saturating_sub(active.started_tick);
        RunningRecord {
            routine: active.routine,
            routine_name: routine.name,
            steps,
            side,
            crossing_name,
            crossing_holds_choice,
            held_spot,
            carried,
            held_body,
            routine_elapsed_seconds: to_secs(routine_elapsed),
            routine_limit_seconds: routine.time_limit.map(to_secs),
        }
    });
}
