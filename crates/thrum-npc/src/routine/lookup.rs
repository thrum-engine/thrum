//! Resolve the step described by a cursor path in a routine definition.

use super::cursor::FrameState;
use super::types::{RoutineId, RoutineSet, Step, StepKind};

pub(super) fn resolve_step_from<'a, Ctx, Char, State, Val, Evt>(
    root: &'a Step<Ctx, Char, State, Val, Evt>,
    frames: &[FrameState<State>],
) -> &'a Step<Ctx, Char, State, Val, Evt> {
    let mut step = root;
    for frame in &frames[1..] {
        step = match &step.kind {
            StepKind::SubRoutine { steps, .. } => &steps[usize::from(frame.step_slot)],
            StepKind::FirstThatCan { alternatives } => &alternatives[usize::from(frame.step_slot)],
            StepKind::Alongside { main, .. } => main.as_ref(),
            _ => unreachable!("non-container frame has child"),
        };
    }
    step
}

pub(super) fn resolve_step<'a, Ctx, Char, State, Val, Evt>(
    routines: &'a RoutineSet<Ctx, Char, State, Val, Evt>,
    routine_id: RoutineId,
    frames: &[FrameState<State>],
) -> &'a Step<Ctx, Char, State, Val, Evt> {
    let routine = routines.get(routine_id).expect("declared routine");
    let root = &routine.steps[usize::from(frames[0].step_slot)];
    resolve_step_from(root, frames)
}

pub(super) fn resolve_step_at<'a, Ctx, Char, State, Val, Evt>(
    routines: &'a RoutineSet<Ctx, Char, State, Val, Evt>,
    routine_id: RoutineId,
    frames: &[FrameState<State>],
    depth: usize,
) -> &'a Step<Ctx, Char, State, Val, Evt> {
    resolve_step(routines, routine_id, &frames[..=depth])
}

pub(super) fn resolve_step_by_slots<'a, Ctx, Char, State, Val, Evt>(
    routines: &'a RoutineSet<Ctx, Char, State, Val, Evt>,
    routine_id: RoutineId,
    slots: &[u16],
) -> &'a Step<Ctx, Char, State, Val, Evt> {
    let routine = routines.get(routine_id).expect("declared routine");
    let mut step = &routine.steps[usize::from(slots[0])];
    for &slot in &slots[1..] {
        step = match &step.kind {
            StepKind::SubRoutine { steps, .. } => &steps[usize::from(slot)],
            StepKind::FirstThatCan { alternatives } => &alternatives[usize::from(slot)],
            StepKind::Alongside { main, .. } => main.as_ref(),
            _ => unreachable!("non-container frame has child"),
        };
    }
    step
}
