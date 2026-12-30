//! Gather the rule's walker and watcher rows, apply the hearing and sight budgets,
//! and return each memory to its original owner.
use crate::{Collider3d, Entity, Family, Level3d, Result, Seconds, Tick, Transform3d};

use super::super::{
    ground::Rooms,
    rows::{Others, Walkers, Watchers},
    senses::Noises3d,
};
use super::{
    Body, EVERY, Hides, LOOKS, Mind, View, Watcher, candidates, placed, waiting, watched_layers,
};

/// Where an entity is in the world, whatever it is attached to.
pub(in super::super) fn place(family: &Family<'_>, who: Entity, own: &Transform3d) -> Transform3d {
    match family.tree().parent(who) {
        Some(_) => family.world3d(who),
        None => *own,
    }
}

pub(in super::super) fn step<'a>(
    walkers: &mut Walkers<'_, '_, '_, '_, '_, '_>,
    others: &Others<'_, '_, '_, '_>,
    watchers: &mut Watchers<'_, '_, '_, '_>,
    noises: &mut Noises3d,
    (level, family, down): (&Level3d<'_>, &Family<'_>, &[Entity]),
    rooms: impl FnOnce(usize) -> Option<Rooms<'a>>,
    tick: Tick,
) -> Result {
    let tree = family.tree();
    let passed = Seconds::lit(1.0) * tick.dt();
    let mut minds = Vec::new();
    for (who, walker, at, collider, _, senses) in walkers.iter_mut() {
        let Some(senses) = senses else { continue };
        minds.push(Mind {
            watcher: Watcher::new(tree, who, at, Some(collider)),
            keeps: walker.keeps(passed),
            down: down.binary_search(&who).is_ok(),
            senses: placed(who, senses, at)?,
        });
    }
    let walking = minds.len();
    for (who, own, senses, collider) in watchers.iter() {
        let at = place(family, who, own);
        minds.push(Mind {
            watcher: Watcher::new(tree, who, &at, collider),
            keeps: None,
            down: down.binary_search(&who).is_ok(),
            senses: placed(who, senses, &at)?,
        });
    }
    if minds.is_empty() {
        noises.0.clear();
        return Ok(());
    }
    let body = |who: Entity| {
        let walker = walkers
            .get(who)
            .map(|(_, _, at, collider, ..)| (*at, collider));
        let other = || {
            let (_, own, collider, _) = others.get(who)?;
            Some((place(family, who, own), collider))
        };
        let (at, collider) = walker.or_else(other)?;
        Body::new(tree, who, &at, collider)
    };
    // What was told is a tick older too, or it would be news to whoever knows it already.
    for (.., ago) in noises.0.iter_mut().filter_map(|noise| noise.tells.as_mut()) {
        *ago += passed;
    }
    // Partitioning the ground is only needed when somebody can hear.
    let listens = |mind: &Mind| !mind.down && mind.senses.hears != 0;
    let rooms = if !noises.0.is_empty() && minds.iter().any(listens) {
        rooms(noises.0.len())
    } else {
        None
    };
    for mind in &mut minds {
        mind.remember(passed, tick, &body);
        if !noises.0.is_empty() && listens(mind) {
            mind.listen(&noises.0, rooms.as_ref(), tick, &body);
        }
    }
    noises.0.clear();
    look(&mut minds, walkers, others, (level, family), tick);
    let mut minds = minds.into_iter();
    let sensing = walkers.iter_mut().filter_map(|(.., senses)| senses);
    for (senses, mind) in sensing.zip(minds.by_ref().take(walking)) {
        *senses = mind.senses;
    }
    for ((_, _, senses, _), mind) in watchers.iter_mut().zip(minds) {
        *senses = mind.senses;
    }
    Ok(())
}

/// Somebody's senses where he is now, or what is wrong with them.
fn look(
    minds: &mut [Mind],
    walkers: &Walkers<'_, '_, '_, '_, '_, '_>,
    others: &Others<'_, '_, '_, '_>,
    (level, family): (&Level3d<'_>, &Family<'_>),
    tick: Tick,
) {
    let tree = family.tree();
    let now = tick.number().0;
    let every = EVERY.ticks(tick.rate).max(1);
    let due = waiting(minds, tick, every);
    if due.is_empty() {
        return;
    }
    let layers = watched_layers(minds, &due);
    let watched = |collider: &Collider3d| layers.binary_search(&collider.layer()).is_ok();
    let people = walkers.iter();
    let people = people.map(|(who, _, at, collider, ..)| (who, at, collider));
    let people = people.filter(|(_, _, collider)| watched(collider));
    let mut bodies: Vec<Body> = people
        .filter_map(|(who, at, collider)| Body::new(tree, who, at, collider))
        .collect();
    let people = others
        .iter()
        .filter(|(_, _, collider, _)| watched(collider));
    bodies.extend(people.filter_map(|(who, own, collider, _)| {
        Body::new(tree, who, &place(family, who, own), collider)
    }));
    let mut solids = None;
    let mut near = Vec::new();
    let mut seen = Vec::new();
    let mut left = LOOKS;
    for (last, index) in due {
        if left == 0 {
            break;
        }
        let Mind {
            watcher, senses, ..
        } = &mut minds[index];
        candidates(watcher, senses, &bodies, &mut near);
        left = left.saturating_sub(near.len().max(1));
        seen.clear();
        if !near.is_empty() {
            let hides = solids.get_or_insert_with(|| {
                let others = others
                    .iter()
                    .map(|(who, own, collider, _)| (who, place(family, who, own), collider));
                Hides::of(tree, others)
            });
            for &(.., position) in &near {
                let body = &bodies[position];
                if watcher.views(senses, body, hides, level) == View::Seen {
                    seen.push(*body);
                }
            }
        }
        senses.see(&seen, tick);
        // Those who begin in one tick are spread over the ticks from their second look on.
        let spread = index as u64 % every;
        senses.looked = Some(if last.is_none() {
            now.saturating_sub(spread)
        } else {
            now
        });
    }
}
