//! What a scene's description names, held against what the scene declares, before the game starts.
//!
//! A name the scene never declared would otherwise do nothing for the whole of play.

use std::any::Any;

use crate::{Error, Result};

use super::{Duration, Expiry, PhaseDefinition, Plan};
use crate::rule::access::Signature;

use crate::definition::scene::{PHASE, spelled};
use crate::definition::scene::{named, short};

/// Every rule and condition of a scene, with what each reads and writes.
pub(crate) fn rules_and_signatures(scene: &Plan) -> Vec<(&'static str, &Signature)> {
    let phases = scene.phases.iter();
    let rules = scene
        .main
        .iter()
        .map(|(_, rule)| rule)
        .chain(&scene.enter)
        .chain(&scene.exit)
        .chain(phases.clone().flat_map(PhaseDefinition::rules));
    let mut all = Vec::new();
    for rule in rules {
        all.push((rule.invoke.name, &rule.invoke.signature));
        for condition in &rule.conditions {
            all.push((condition.name, &condition.signature));
        }
    }
    for phase in phases {
        if let Some(Duration::Read(read)) = &phase.duration {
            all.push((read.name, &read.signature));
        }
    }
    if let Some((_, spawn)) = &scene.player_spawn {
        all.push((spawn.name, &spawn.signature));
    }
    for deal in &scene.deals {
        all.push((deal.callback().name, &deal.callback().signature));
    }
    all
}

/// Tile callbacks are registered separately and can name types absent from the rules.
pub(crate) fn needs_spatial_set(scene: &Plan) -> bool {
    signatures(scene)
        .chain(scene.tiles.callbacks().map(|spawn| &spawn.invoke.signature))
        .any(Signature::needs_spatial_set)
}

pub(crate) fn signatures(scene: &Plan) -> impl Iterator<Item = &Signature> {
    rules_and_signatures(scene)
        .into_iter()
        .map(|(_, signature)| signature)
}

/// Declare the phases a scene need not spell out, then refuse the ones it names and never enters.
pub(crate) fn phases(definition: &mut Plan) -> Result {
    let scene = named(definition.label);
    for value in std::mem::take(&mut definition.known_phases.plain) {
        if !definition
            .phase_values
            .iter()
            .any(|known| known.equals(value.as_ref()))
        {
            definition.phase_values.push(value);
            definition.phases.push(PhaseDefinition::default());
        }
    }
    let kind = definition.known_phases.kind;
    if let Some(stray) = definition
        .phase_values
        .iter()
        .find(|value| Some(value.id()) != kind)
    {
        let value = spelled(stray.label(), &stray.describe());
        let first = definition
            .first_phase
            .map(|first| &definition.phase_values[first]);
        return Err(first.map_or_else(
            || {
                Error::refused(
                    PHASE,
                    scene,
                    format!(
                        "the scene describes phase {value}, and never says which phase it starts in"
                    ),
                    format!("Add scene.phases({value}), naming the first phase."),
                )
            },
            |first| {
                Error::refused(
                    PHASE,
                    scene,
                    format!(
                        "the scene starts in a phase of type {}, so it is never in phase {value}",
                        short(first.label())
                    ),
                    "Make every phase of one scene a value of one type.",
                )
            },
        ));
    }
    for (value, phase) in definition.phase_values.iter().zip(&definition.phases) {
        if phase.duration.is_some() || phase.expiry.is_none() {
            continue;
        }
        let value = spelled(value.label(), &value.describe());
        let call = match phase.expiry {
            Some(Expiry::Phase(_)) => "then",
            _ => "then_run",
        };
        return Err(Error::refused(
            "T0220",
            scene,
            format!("phase {value} says .{call}(..), and never how long the phase lasts"),
            format!(
                "Say its length first: scene.phase({value}).lasts(seconds(3)).{call}(..). To leave it from a rule instead, use phase.go_to(..)."
            ),
        ));
    }
    rules(definition, scene)
}

/// Refuse a rule that waits for a phase the scene is never in.
fn rules(definition: &Plan, scene: &str) -> Result {
    let declared: Vec<&dyn Any> = definition
        .phase_values
        .iter()
        .map(|value| value.any())
        .collect();
    let in_phases = definition.phases.iter().flat_map(PhaseDefinition::rules);
    let all = definition
        .main
        .iter()
        .map(|(_, rule)| rule)
        .chain(&definition.enter)
        .chain(&definition.exit)
        .chain(in_phases);
    for rule in all {
        let Some((kind, value)) = rule
            .phases
            .iter()
            .find_map(|phases| phases.missing(&declared))
        else {
            continue;
        };
        let value = spelled(kind, &value);
        let rule = format!("{scene}, {}", rule.invoke.name);
        return Err(match definition.phase_values.first() {
            None => Error::refused(
                PHASE,
                rule,
                format!("the rule runs .during({value}), and the scene has no phases"),
                format!("Add scene.phases({value}), naming the phase the scene starts in."),
            ),
            Some(first) if first.label() != kind => Error::refused(
                PHASE,
                rule,
                format!(
                    "the rule runs .during({value}), and the scene's phases are of type {}",
                    short(first.label())
                ),
                format!("Name a phase of type {}.", short(first.label())),
            ),
            Some(_) => Error::refused(
                PHASE,
                rule,
                format!("the rule runs .during({value}), and the scene never declares that phase"),
                format!("Declare it in the scene with scene.phase({value})."),
            ),
        });
    }
    Ok(())
}
