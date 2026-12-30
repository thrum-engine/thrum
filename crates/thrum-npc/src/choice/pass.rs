//! Score a character's options and commit its choice, with or without a tier clock.

use super::{About, Choice, Mind, Reason, Scoring, Wake, Why};
use crate::{Entity, Tier, TierConfig, TierCounts};

/// What a think function is told: the character's current choice and the ticks since it last
/// scored, the same in every tier.
#[derive(Clone, Copy, Debug)]
pub struct ThinkView {
    /// The character.
    pub character: Entity,
    /// This tick.
    pub tick: u64,
    /// Ticks since it last scored.
    pub elapsed: u64,
    /// Its choice before this scoring.
    pub current: Choice,
    /// The last routine failure or time-out on this character, if any.
    pub last_failure: Option<crate::RoutineFailure>,
}

/// Run one character's turn of the think pass at a tick.
///
/// Clears last tick's change. When the character is due, by its cadence or a mark, the game's
/// `score` lists its candidates and the winner is committed: the highest score, with ties to the
/// earlier option and then the earlier target, unless the current candidate is kept by the bonus
/// or held by the minimum stay. A mark ends the minimum stay; done and a let-go end the bonus as
/// well. A held choice is not scored. Writes the record to `why` when given; whether it is given
/// changes nothing else. Returns whether the character was due.
pub fn think(
    character: Entity,
    choice: &mut Choice,
    tick: u64,
    mind: &Mind<'_>,
    scoring: &mut Scoring,
    score: impl FnOnce(&ThinkView, &mut Scoring),
    why: Option<&mut Why>,
) -> bool {
    let Mind {
        cadence,
        commitment,
        events,
    } = *mind;
    choice.changed = false;
    if !choice.due(cadence, tick) {
        return false;
    }
    let view = ThinkView {
        character,
        tick,
        elapsed: tick.saturating_sub(choice.last),
        current: *choice,
        last_failure: None,
    };
    let wake = choice.wake.take();
    choice.last = tick;
    scoring.clear();
    let before = choice.option.map(|option| (option, choice.about));
    if choice.held {
        if let Some(why) = why {
            *why = Why {
                character,
                tick,
                elapsed: view.elapsed,
                before,
                reason: Some(Reason::Held),
                bonus: commitment.bonus,
                ..Why::default()
            };
        }
        return true;
    }
    score(&view, scoring);
    scoring.finish();
    let candidates = &scoring.candidates;
    let mut highest: Option<usize> = None;
    for (i, c) in candidates.iter().enumerate() {
        // Earlier options win ties, then earlier targets: list order within an option.
        let better = highest.is_none_or(|h| {
            let b = &candidates[h];
            c.score > b.score || (c.score == b.score && c.option < b.option)
        });
        if better {
            highest = Some(i);
        }
    }
    let current = before.and_then(|(option, about)| {
        candidates
            .iter()
            .position(|c| c.option == option && c.about.same(&about))
    });
    let free = matches!(wake, Some(Wake::Done | Wake::LetGo));
    let event = match wake {
        Some(Wake::Event(e)) => Some(events.get(usize::from(e)).copied().unwrap_or("event")),
        _ => None,
    };
    let stood = tick.saturating_sub(choice.since);
    let (winner, reason) = match (highest, current) {
        (None, _) => (None, Reason::Highest),
        (Some(h), Some(c)) if !free && h != c => {
            let within = event.is_none() && stood < u64::from(commitment.stay);
            if within {
                (Some(c), Reason::Stay)
            } else if candidates[h].score <= candidates[c].score + commitment.bonus {
                (Some(c), event.map_or(Reason::Bonus, Reason::Event))
            } else {
                (Some(h), event.map_or(Reason::Highest, Reason::Event))
            }
        }
        (Some(h), _) => (
            Some(h),
            if free && wake == Some(Wake::Done) {
                Reason::Done
            } else {
                event.map_or(Reason::Highest, Reason::Event)
            },
        ),
    };
    match winner {
        Some(w) => choice.set(candidates[w].option, candidates[w].about, tick),
        None => {
            if choice.option.is_some() {
                choice.previous = choice.option;
                choice.option = None;
                choice.about = About::Nothing;
                choice.since = tick;
                choice.changed = true;
            }
        }
    }
    if let Some(why) = why {
        why.character = character;
        why.tick = tick;
        why.elapsed = view.elapsed;
        why.candidates.clone_from(&scoring.candidates);
        why.winner = winner;
        why.highest = highest;
        why.before = before;
        why.reason = Some(reason);
        why.stood = (reason == Reason::Stay).then_some((stood, commitment.stay));
        why.kept_by_bonus =
            reason != Reason::Stay && winner.is_some() && winner == current && winner != highest;
        why.bonus = commitment.bonus;
    }
    true
}

/// Run one character's turn of the think pass under simulation level of detail.
///
/// Dormant characters are never scored. Full, Reduced and Far characters are scored at their
/// tier's cadence (or immediately when marked to think now, such as on waking), and the scoring
/// function receives the exact ticks since the last scoring in [`ThinkView::elapsed`]. Records
/// the run in `tier_counts.think`.
pub fn think_tiered(
    character: Entity,
    choice: &mut Choice,
    tiered: (Tier, &TierConfig, &mut TierCounts),
    tick: u64,
    mind: &Mind<'_>,
    scoring: (&mut Scoring, Option<&mut Why>),
    score: impl FnOnce(&ThinkView, &mut Scoring),
) -> bool {
    let (tier, config, tier_counts) = tiered;
    let (scoring, why) = scoring;
    let Some(cadence) = config.think_cadence(tier, mind.cadence) else {
        choice.changed = false;
        return false;
    };
    let tiered_mind = Mind { cadence, ..*mind };
    let ran = think(character, choice, tick, &tiered_mind, scoring, score, why);
    if ran {
        tier_counts.think[tier.index()] += 1;
    }
    ran
}
