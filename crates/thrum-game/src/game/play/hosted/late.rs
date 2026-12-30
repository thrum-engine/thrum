//! Tells the attached tool's memory of late pictures what each call of the game does.

use std::time::Duration;

use thrum_core::noted::{self, Work};

use super::{clock::Instant, report::DevFrames};
use crate::{TestGame, dev::late::Late};

fn late(game: &mut TestGame) -> Option<&mut Late> {
    game.tools.link_mut().as_mut().map(|link| &mut link.late)
}

/// Step the game, and remember how long the tick took.
pub(super) fn step(game: &mut TestGame) -> crate::Result {
    if game.tools.link().is_none() {
        return game.step();
    }
    let start = Instant::now();
    let stepped = game.step();
    let tick = game.session.world().tick();
    if let Some(late) = late(game) {
        late.ticked(tick, start.elapsed());
    }
    stepped
}

/// A call of the game begins.
pub(super) fn begins(frames: Option<&DevFrames>, game: &mut TestGame, now: Duration) {
    let Some(link) = game.tools.link_mut().as_deref_mut() else {
        return;
    };
    let world = game.session.world_mut();
    let display = !link.has_no_display();
    // Retrospective hitch costs start with the first picture. They
    // never reactivate a closed profile or clear every rule's row.
    world.track_hitches(&game.screens.active().primary().notes);
    let program = game.definition.program();
    let late = &mut link.late;
    late.follow(&game.screens.active().primary().notes);
    if let Some(frames) = frames {
        frames.complete(late);
    }
    late.begin(now, display, |rule| program.rule_name(rule));
}

/// The world has gone as far as it does for this picture. Keep what its rules did, for it and for whoever
/// asked for the picture's costs.
pub(super) fn advanced(frames: Option<&DevFrames>, game: &mut TestGame, still: bool) {
    let Some(link) = game.tools.link_mut().as_deref_mut() else {
        return;
    };
    let world = game.session.world_mut();
    let tick = world.tick();
    let Some(profile) = &world.authority().profile else {
        return;
    };
    let (ticks, ran) = profile.take_call();
    if link.costs.armed()
        && let Some(frames) = frames
    {
        let call = game.definition.program().call_costs(ticks, &ran);
        frames.costs().call = Some(call);
    }
    link.late.advanced(tick, ran, still);
}

/// Before the game is called, a saved change can be brought in.
pub(super) fn arrives(game: &mut TestGame) -> noted::Notes {
    if let Some(late) = late(game) {
        late.arrive();
    }
    game.screens.active().primary().notes.clone()
}

pub(super) fn drew(game: &mut TestGame, start: Instant) {
    if let Some(late) = late(game) {
        late.drew(start.elapsed());
    }
}

/// What a tool has the game do, by name.
pub(super) fn for_a_tool<T>(
    notes: &noted::Notes,
    what: &'static str,
    run: impl FnOnce() -> T,
) -> T {
    notes.time(Work::Tool, || what.into(), run)
}
