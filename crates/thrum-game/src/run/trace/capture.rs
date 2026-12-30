use super::{Fields, Inputs, Observation, RuleTrace};
use crate::{
    definition::column::Bindings,
    execution::program::Slot,
    runtime::{Candidate, Transition},
};
use crate::{
    names::presented,
    rule::access::{Kind, Parameter},
    runtime::collect_entities,
};
use serde_json::{Value, json};
use std::{borrow::Cow, collections::BTreeSet};
use thrum_core::sim::{AccessMode, WorldRead};
fn transition(candidate: &Candidate) -> Value {
    let requests = candidate.requests.lock().expect("requests");
    match &requests.next {
        Some(Transition::Phase(index)) => json!({"phase":index}),
        Some(Transition::Scene(index, data)) => {
            json!({"scene":index,"value":data.read_fields(&candidate.layers)})
        }
        None => Value::Null,
    }
}

impl Observation {
    fn fields(&self, world: &WorldRead<'_>, c: &Candidate, bindings: &Bindings) -> Fields {
        let mut fields = Fields::default();
        for &id in &self.resources {
            if let Some(value) = c.state.resources.value(id) {
                fields.data.insert(
                    format!("resource/{}", presented(value.label())),
                    value.copy_box().into(),
                );
            }
        }
        if self.structural || !self.columns.is_empty() {
            let mut entities = Vec::new();
            collect_entities(world, &mut entities);
            for (entity, handle) in entities {
                let key = format!("{:032x}", entity.0);
                if self.structural {
                    let tree = &c.state.hierarchy.tree;
                    fields.entities.insert(key.clone(),json!({"enabled":!tree.explicitly_disabled(entity),"parent":tree.parent(entity).map(|p|format!("{:032x}",p.0))}));
                }
                for col in &self.columns {
                    if let Some(value) = (col.keep)(bindings, world, handle) {
                        fields
                            .data
                            .insert(format!("component/{key}/{}", presented(col.name)), value);
                    }
                }
            }
        }
        fields
    }

    fn changes(&self, after: &Fields, c: &Candidate) -> Vec<Value> {
        let mut changes = Vec::new();
        for key in self
            .before
            .entities
            .keys()
            .chain(after.entities.keys())
            .collect::<BTreeSet<_>>()
        {
            let (before, after) = (self.before.entities.get(key), after.entities.get(key));
            if before != after {
                let kind = if before.is_none() {
                    "spawn"
                } else if after.is_none() {
                    "despawn"
                } else if before.map(|v| &v["enabled"]) != after.map(|v| &v["enabled"]) {
                    if after.is_some_and(|v| v["enabled"] == true) {
                        "enable"
                    } else {
                        "disable"
                    }
                } else {
                    "set_parent"
                };
                changes.push(json!({"kind":kind,"entity":key,"before":before,"after":after}));
                if matches!(kind, "enable" | "disable")
                    && before.map(|v| &v["parent"]) != after.map(|v| &v["parent"])
                {
                    changes.push(
                        json!({"kind":"set_parent","entity":key,"before":before,"after":after}),
                    );
                }
            }
        }
        for key in self
            .before
            .data
            .keys()
            .chain(after.data.keys())
            .collect::<BTreeSet<_>>()
        {
            let (before, after) = (self.before.data.get(key), after.data.get(key));
            if before.zip(after).is_some_and(|(a, b)| a.equals(b.as_ref())) {
                continue;
            }
            let kind = if before.is_none() {
                "insert"
            } else if after.is_none() {
                "remove"
            } else {
                "write"
            };
            changes.push(json!({"kind":kind,"path":key,"before":before.map(|v|v.read_fields(&c.layers)),"after":after.map(|v|v.read_fields(&c.layers))}));
        }
        for &(id, name, count) in &self.emitted {
            for event in c.events.emitted(id, count, &c.layers) {
                changes.push(json!({"kind":"event","type":presented(name),"value":event}));
            }
        }
        if let Some(before) = &self.level {
            let after = c.state.environment.level.trace_pieces(&c.layers);
            if before != &after {
                changes.push(json!({"kind":"level","before":before,"after":after}));
            }
        }
        if let Some(before) = &self.level3d {
            let after = c.state.environment.level3d.trace_pieces(&c.layers);
            if before != &after {
                changes.push(json!({"kind":"level3d","before":before,"after":after}));
            }
        }
        let next = transition(c);
        if self.transition != next {
            changes.push(json!({"kind":"transition","before":self.transition,"after":next}));
        }
        self.requested(c, &mut changes);
        changes
    }

    /// What the rule asked of the SDK rather than wrote to a value of the game's own.
    fn requested(&self, c: &Candidate, changes: &mut Vec<Value>) {
        changes.extend(c.state.offers.trace_changes(&self.offers, &c.layers));
        for seat in 0..crate::player::SEAT_COUNT {
            let (before, after) = (
                self.roster.occupant(seat),
                c.state.players.roster.occupant(seat),
            );
            if before != after {
                let [before, after] =
                    [before, after].map(|entry| entry.map(|entry| crate::Data::dev_read(&entry)));
                changes.push(json!({"kind":"player","seat":seat,"before":before,"after":after}));
            }
        }
        if self.controls != c.state.players.input {
            let (before, after) = (
                self.controls.trace_fields(),
                c.state.players.input.trace_fields(),
            );
            for (key, after) in after.as_object().into_iter().flatten() {
                // A seat that was just taken has no controls before. Its player row says so.
                if let Some(before) = before.get(key).filter(|before| *before != after)
                    && let Some((seat, map)) = key.split_once('/')
                {
                    let seat = seat.parse::<usize>().ok();
                    changes.push(json!({"kind":"bot_input","seat":seat,"map":map,"before":before,"after":after}));
                }
            }
        }
        for save in &c.save_requests[self.saves..] {
            changes
                .push(json!({"kind":"save","type":presented(save.name),"slot":save.slot.name()}));
        }
    }
}

impl RuleTrace {
    pub(in crate::run) fn start(
        &mut self,
        index: usize,
        slot: &Slot,
        bindings: &Bindings,
        world: &WorldRead<'_>,
        c: &Candidate,
    ) {
        self.current = None;
        let Some((scene, phase, rule)) = slot.step.profile_rule() else {
            return;
        };
        if scene != c.state.stage.scene {
            return;
        }
        let reason = if phase.is_some() && phase != c.state.stage.phase {
            "inactive_phase"
        } else if c.state.paused() {
            "paused"
        } else if c.state.rules_wait() {
            "hit_stop"
        } else {
            "inactive_phase"
        };
        self.rows.push(
            json!({"slot":index,"rule":presented(rule.invoke.name),"ran":false,"skip":reason,"reads":[],"changes":[]}),
        );
        let sig = &rule.invoke.signature;
        let mut item = Observation {
            structural: slot.writes_structure,
            columns: slot
                .columns
                .iter()
                .filter(|(_, mode)| *mode == AccessMode::Write)
                .map(|(col, _)| *col)
                .collect(),
            resources: Vec::new(),
            before: Fields::default(),
            emitted: Vec::new(),
            commands: c
                .state
                .commands
                .iter()
                .filter(|m| sig.1.iter().any(|reader| reader.kind() == m.kind()))
                .map(|m| {
                    (
                        m.send_identity(),
                        m.name(),
                        m.player().seat(),
                        m.value().read_fields(&c.layers),
                    )
                })
                .collect(),
            answers: c.state.offers.pending_answers(),
            // Only a direct &A is passed as the acting player's control.
            // A separate Inputs<B> in the same function can look up any
            // seat or none, even if B is the same map as A.
            maps: sig
                .0
                .iter()
                .filter_map(|parameter| match parameter {
                    Parameter::Input(_, map, true) => Some(presented(map.name)),
                    _ => None,
                })
                .collect(),
            seats: Vec::new(),
            reads: BTreeSet::new(),
            level: sig
                .edits_level2d()
                .then(|| c.state.environment.level.trace_pieces(&c.layers)),
            level3d: sig
                .edits_level3d()
                .then(|| c.state.environment.level3d.trace_pieces(&c.layers)),
            transition: transition(c),
            offers: std::sync::Arc::clone(&c.state.offers),
            roster: c.state.players.roster.clone(),
            controls: c.state.players.input.clone(),
            saves: c.save_requests.len(),
            inputs: Inputs::count(sig, world, c),
        };
        for param in &sig.0 {
            if let Parameter::Exclusive(_, a) = param {
                if a.kind == Kind::Resource && a.write {
                    item.resources.push(a.id);
                }
                if a.kind == Kind::EventWriter {
                    let count = c
                        .events
                        .lengths()
                        .find(|(id, _)| *id == a.id)
                        .map_or(0, |(_, n)| n);
                    item.emitted.push((a.id, a.name, count));
                }
            }
        }
        item.before = item.fields(world, c, bindings);
        self.current = Some(item);
    }
    pub(crate) fn read(&mut self, map: &'static str, seat: usize) {
        if let Some(item) = &mut self.current {
            item.reads.insert((presented(map), seat));
        }
    }

    pub(in crate::run) fn skip(&mut self, reason: &str) {
        if self.current.is_some() {
            self.rows.last_mut().expect("rule")["skip"] = json!(reason);
        }
    }
    pub(in crate::run) fn ran(&mut self, seat: Option<usize>) {
        if let Some(item) = &mut self.current {
            item.seats.extend(seat);
            let row = self.rows.last_mut().expect("rule");
            row["ran"] = json!(true);
            row["skip"] = Value::Null;
        }
    }

    pub(in crate::run) fn after(
        &mut self,
        world: &WorldRead<'_>,
        c: &Candidate,
        bindings: &Bindings,
    ) {
        let Some(item) = &self.current else { return };
        let row = self.rows.last_mut().expect("rule");
        if row["ran"] != true && item.reads.is_empty() {
            return;
        }
        let mut reads = Vec::new();
        for (id, name, seat, value) in &item.commands {
            if !c.state.commands.iter().any(|m| m.send_identity() == *id) {
                reads.push(
                    json!({"kind":"Commands","type":presented(name),"seat":seat,"fields":value}),
                );
            }
        }
        let remaining = c.state.offers.pending_answers();
        for reply in &item.answers {
            if !remaining.contains(reply) {
                reads.push(json!({"kind":"Offers::accept","seat":reply.player.seat(),"offer":crate::Data::dev_read(&reply.key().1),"choice":reply.choice().read_fields(&c.layers)}));
            }
        }
        if let Some(entries) = self.actions.as_object() {
            for (key, after) in entries {
                let Some((seat, map)) = key.split_once('/') else {
                    continue;
                };
                let Ok(seat) = seat.parse::<usize>() else {
                    continue;
                };
                let control = item.maps.contains(&Cow::Borrowed(map)) && item.seats.contains(&seat);
                for (kind, used) in [
                    ("control", control),
                    ("Inputs", item.reads.contains(&(Cow::Borrowed(map), seat))),
                ] {
                    if used {
                        reads.push(json!({"kind":kind,"seat":seat,"map":map,"changed":self.previous[key]!=*after}));
                    }
                }
            }
        }
        row["reads"] = Value::Array(reads);
        if row["ran"] == true {
            item.inputs.describe(row, &item.seats);
        }
        self.barrier(world, c, bindings);
    }

    pub(crate) fn barrier(&mut self, world: &WorldRead<'_>, c: &Candidate, bindings: &Bindings) {
        if let Some(item) = &self.current {
            let row = self.rows.last_mut().expect("rule");
            if row["ran"] == true {
                let changes = item.changes(&item.fields(world, c, bindings), c);
                row["why"] = if changes.is_empty() {
                    item.inputs.explain(&item.seats).into()
                } else {
                    Value::Null
                };
                row["changes"] = Value::Array(changes);
            }
        }
    }
}

use crate::{
    ids::value::short_type,
    rule::access::{Matches, Signature},
};
impl Inputs {
    /// Count before the rule runs, over the world it is about to read.
    fn count(signature: &Signature, world: &WorldRead<'_>, c: &Candidate) -> Self {
        let mut inputs = Self::default();
        let mut entities = Vec::new();
        for parameter in &signature.0 {
            match parameter {
                Parameter::Query(name, projection) => {
                    if entities.is_empty() {
                        collect_entities(world, &mut entities);
                    }
                    let tree = &c.state.hierarchy.tree;
                    let matches =
                        projection.matches_in(world, &entities, |entity| tree.is_disabled(entity));
                    inputs.queries.push((short_type(name), matches));
                }
                Parameter::Events(name, id, kind) => {
                    let waiting = c
                        .events
                        .lengths()
                        .find_map(|(found, count)| (found == *id).then_some(count));
                    inputs
                        .events
                        .push((short_type(name), short_type(kind), waiting.unwrap_or(0)));
                }
                Parameter::Character(_, column, write) => {
                    let form = if *write { "&mut " } else { "&" };
                    let taken = format!("{form}{}", short_type(column.name));
                    inputs.character.get_or_insert_default().push(taken);
                }
                Parameter::CharacterIdentity(_) => {
                    inputs.character.get_or_insert_default();
                }
                // The events have a row of their own.
                #[cfg(feature = "multiplayer")]
                Parameter::ConfirmedOnly("Events") => {}
                other => {
                    // Bot controls declare a map and a writer under one name.
                    let name = short_type(other.name());
                    if !inputs.others.contains(&name) {
                        inputs.others.push(name);
                    }
                }
            }
        }
        if inputs.character.is_some() {
            let roster = c.state.players.roster.iter();
            inputs.characters = roster
                .filter_map(|entry| Some((entry.player.seat(), entry.character?)))
                .collect();
        }
        inputs
    }

    /// `seats` are the players the rule ran for, when it is a control.
    fn describe(&self, row: &mut Value, seats: &[usize]) {
        if let Some(components) = &self.character {
            row["characters"] = self
                .characters
                .iter()
                .filter(|(seat, _)| seats.contains(seat))
                .map(|(seat, entity)| {
                    json!({"seat": seat, "entity": format!("{:032x}", entity.0), "components": components})
                })
                .collect();
        }
        row["queries"] = self
            .queries
            .iter()
            .map(|(name, matches)| {
                let needs = matches.requirements.iter().map(|row| row.text.as_str());
                let mut query = json!({
                    "name": name, "matched": matches.matched, "of": matches.entities,
                    "needs": needs.collect::<Vec<_>>(),
                });
                if matches.matched == 0 {
                    query["excluded_by"] = matches
                        .blame()
                        .into_iter()
                        .map(|row| {
                            json!({"needs": row.text, "excluded": row.excluded, "alone": row.alone})
                        })
                        .collect();
                }
                query
            })
            .collect();
        if !self.events.is_empty() {
            row["events"] = self
                .events
                .iter()
                .map(
                    |(name, kind, waiting)| json!({"name": name, "type": kind, "waiting": waiting}),
                )
                .collect();
        }
    }

    /// One sentence for each input that came up empty, or what the rule was given when none did.
    fn explain(&self, seats: &[usize]) -> String {
        let mut empty: Vec<_> = self
            .queries
            .iter()
            .filter(|(_, matches)| matches.matched == 0)
            .map(|(name, matches)| nothing_matched(name, matches))
            .collect();
        empty.extend(
            self.events
                .iter()
                .filter(|(_, _, waiting)| *waiting == 0)
                .map(|(name, kind, _)| format!("`{name}` had no {kind} event to read.")),
        );
        if !empty.is_empty() {
            return empty.join(" ");
        }
        let mut given: Vec<_> = self
            .queries
            .iter()
            .map(|(name, matches)| format!("`{name}` matched {}", entities(matches.matched)))
            .chain(
                self.events
                    .iter()
                    .map(|(name, _, waiting)| format!("`{name}` had {waiting} waiting")),
            )
            .collect();
        if let Some(components) = &self.character {
            let whose: Vec<_> = seats.iter().map(|seat| format!("seat {seat}")).collect();
            let taken = if components.is_empty() {
                String::new()
            } else {
                format!(" (`{}`)", components.join("`, `"))
            };
            given.push(format!(
                "it was given the character of {}{taken}",
                whose.join(" and ")
            ));
        }
        if !self.others.is_empty() {
            given.push(format!("it takes `{}`", self.others.join("`, `")));
        }
        let mut told = "The rule ran and wrote no value that differs".to_owned();
        if !given.is_empty() {
            told = format!("{told}: {}", given.join(", and "));
        }
        told + "."
    }
}

fn entities(count: usize) -> String {
    if count == 1 {
        "1 entity".to_owned()
    } else {
        format!("{count} entities")
    }
}

fn nothing_matched(name: &str, matches: &Matches) -> String {
    if matches.entities == 0 {
        return format!("`{name}` matched nothing: the world has no entities.");
    }
    let mut blame = matches.blame();
    // Entities one need away say the most. When there are none, no entity is close.
    if blame.first().is_some_and(|row| row.alone > 0) {
        blame.retain(|row| row.alone > 0);
    }
    let reasons: Vec<_> = blame
        .iter()
        .map(|row| {
            if row.alone > 0 {
                let has = if row.alone == 1 { "has" } else { "have" };
                format!(
                    "{} {has} everything it needs but {}",
                    entities(row.alone),
                    row.text
                )
            } else {
                format!(
                    "{} of {} are {}",
                    row.excluded, matches.entities, row.failing
                )
            }
        })
        .collect();
    format!(
        "`{name}` matched none of {}: {}.",
        entities(matches.entities),
        reasons.join(", and ")
    )
}
