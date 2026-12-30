//! Tier-aware scheduling of think and act passes for characters with routines.

use super::{
    context::{ActInput, ActState},
    cursor::Cursor,
    exec::{act_character, think_with_routine_and_memory},
    types::RoutineSet,
};
use crate::{
    Choice, Entity, Holds, Memory, Mind, Scoring, ThinkView, Tier, TierConfig, TierCounts, Why,
};

/// Run the think pass for a character with a routine under simulation level of detail.
///
/// Dormant characters are never scored. Full, Reduced and Far characters are scored at their
/// tier's cadence (or immediately when marked to think now), recording the run in
/// `tier_counts.think`.
pub fn think_with_routine_tiered<Ctx, Char, State, Val, Evt>(
    character: Entity,
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    target: (&mut Choice, &mut Cursor<State, Val>),
    context: (Option<&Holds>, Option<&Memory>),
    tiered: (Tier, &TierConfig, &mut TierCounts),
    tick_mind: (u64, &Mind<'_>),
    scoring: (
        &mut Scoring,
        Option<&mut Why>,
        impl FnOnce(&ThinkView, &mut Scoring),
    ),
) -> bool {
    let (tier, config, tier_counts) = tiered;
    let (tick, mind) = tick_mind;
    let (scoring, why, score) = scoring;
    let Some(cadence) = config.think_cadence(tier, mind.cadence) else {
        target.0.changed = false;
        return false;
    };
    let tiered_mind = Mind { cadence, ..*mind };
    let ran = think_with_routine_and_memory(
        character,
        routines,
        target,
        context,
        tick,
        &tiered_mind,
        scoring,
        score,
        why,
    );
    if ran {
        tier_counts.think[tier.index()] += 1;
    }
    ran
}

/// Run the act pass for one character under simulation level of detail.
///
/// - [`Tier::Dormant`]: no step runs.
/// - [`Tier::Full`]: runs every tick.
/// - [`Tier::Reduced`] and [`Tier::Far`]: runs on the tier's interval (or on the tick the
///   character woke from Dormant), with custom steps told the exact ticks since they last ran.
///
/// Records the run in `tier_counts.act`. Returns whether the act pass ran this tick.
pub fn act_character_tiered<Ctx, Char, State, Val, Evt>(
    routines: &RoutineSet<Ctx, Char, State, Val, Evt>,
    input: &ActInput<'_, Ctx>,
    state: &mut ActState<'_, Char, State, Val, Evt>,
    tiered: (Tier, &TierConfig, &mut TierCounts),
    number: u32,
    woke_this_tick: bool,
) -> bool
where
    State: Default,
    Val: Default,
{
    let (tier, config, tier_counts) = tiered;
    if !config.act_due(tier, number, input.tick, woke_this_tick) {
        return false;
    }
    act_character(routines, input, state);
    tier_counts.act[tier.index()] += 1;
    true
}
