//! Ownership of spots and holds through transfers, settlement and unwinding the routine stack.

use super::cursor::{ActiveRoutine, FrameState, SideStack};
use super::lookup::resolve_step_at;
use super::outbox::ActOutbox;
use super::types::{RoutineSet, StepKind};
use crate::{Entity, SpotRef};
use thrum_sim3d::Vector3;

/// Release or cancel a frame's pending spot claim when the frame aborts before transferring it.
///
/// If the claim has not settled yet (`awaiting_claim`), cancel the unsettled request in
/// `outbox.claims` so `settle_act_pass` does not grant and leak it. Otherwise queue a release.
pub(super) fn release_pending_spot<State, Evt>(
    frame: &FrameState<State>,
    character: Entity,
    outbox: &mut ActOutbox<Evt>,
) {
    if let Some(spot) = frame.pending_spot {
        if frame.resolved.awaiting_claim {
            outbox.claims.cancel(character, spot);
        } else {
            outbox.releases.push((character, spot));
        }
    }
}

pub(super) fn release_frame_owned_holds<State, Evt>(
    frame: &mut FrameState<State>,
    character: Entity,
    position: Vector3,
    outbox: &mut ActOutbox<Evt>,
) {
    if let Some(ex) = frame.extra.as_deref_mut() {
        if let Some(thing) = ex.carried.take() {
            outbox.hold_releases.push((character, thing, position));
        }
        if let Some(body) = ex.held_body.take() {
            outbox.hold_releases.push((character, body, position));
        }
    }
    frame.prune_extra();
}

pub(super) fn release_pending_hold<State, Evt>(
    frame: &FrameState<State>,
    character: Entity,
    position: Vector3,
    outbox: &mut ActOutbox<Evt>,
) {
    if let Some(ex) = frame.extra.as_deref()
        && let Some(target) = ex.target_entity
    {
        if ex.awaiting_hold {
            outbox.hold_requests.cancel(character, target);
        } else {
            outbox.hold_releases.push((character, target, position));
        }
    }
}

pub(super) fn is_spot_tracked_in_side<State>(side: &SideStack<State>, spot: SpotRef) -> bool {
    side.frames.iter().any(|f| {
        f.held_spot == Some(spot)
            || f.pending_spot == Some(spot)
            || f.side
                .as_ref()
                .is_some_and(|nested| !nested.ended && is_spot_tracked_in_side(nested, spot))
    })
}

pub(super) fn is_spot_tracked_in_active<State, Val>(
    active: &ActiveRoutine<State, Val>,
    spot: SpotRef,
) -> bool {
    active.held_spot == Some(spot)
        || active.frames.iter().any(|f| {
            f.held_spot == Some(spot)
                || f.pending_spot == Some(spot)
                || f.side
                    .as_ref()
                    .is_some_and(|side| !side.ended && is_spot_tracked_in_side(side, spot))
        })
}

pub(super) fn collect_side_tracked_spots<State>(side: &SideStack<State>, out: &mut Vec<SpotRef>) {
    for frame in &side.frames {
        if let Some(s) = frame.held_spot {
            out.push(s);
        }
        if let Some(s) = frame.pending_spot {
            out.push(s);
        }
        if let Some(nested) = &frame.side
            && !nested.ended
        {
            collect_side_tracked_spots(nested, out);
        }
    }
}

pub(super) fn collect_active_tracked_spots<State, Val>(
    active: &ActiveRoutine<State, Val>,
    out: &mut Vec<SpotRef>,
) {
    if let Some(s) = active.held_spot {
        out.push(s);
    }
    for frame in &active.frames {
        if let Some(s) = frame.held_spot {
            out.push(s);
        }
        if let Some(s) = frame.pending_spot {
            out.push(s);
        }
        if let Some(side) = &frame.side
            && !side.ended
        {
            collect_side_tracked_spots(side, out);
        }
    }
}

pub(super) fn transfer_spot_with_routines<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    active: &mut ActiveRoutine<State, Val>,
    character: Entity,
    spot: SpotRef,
    outbox: &mut ActOutbox<Evt>,
) {
    let len = active.frames.len();
    for depth in (0..len.saturating_sub(1)).rev() {
        let step = resolve_step_at(routines, active.routine, &active.frames, depth);
        if matches!(step.kind, StepKind::SubRoutine { .. }) {
            if let Some(old) = active.frames[depth].held_spot.replace(spot)
                && old != spot
            {
                outbox.releases.push((character, old));
            }
            return;
        }
    }
    if let Some(old) = active.held_spot.replace(spot)
        && old != spot
    {
        outbox.releases.push((character, old));
    }
}
