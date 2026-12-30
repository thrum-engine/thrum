//! Describe the slots the dispatcher actually uses, including conditions,
//! implicit columns and structural permits. A witness uses the same slot number.

use std::collections::BTreeSet;

use super::{Program, Slot, Step};
use crate::{
    names::presented,
    rule::access::{Kind, Parameter},
};
use serde_json::{Value, json};
use thrum_core::sim::AccessMode;

impl Program {
    pub(crate) fn rule_schedule(&self) -> Value {
        Value::Array(self.schedule.slots.iter().enumerate().filter_map(|(index,slot)| {
            let step=slot.step.as_ref();
            let (stage,phase)=match step {
                Step::Main(_,phase,_)=>("rule",*phase),
                Step::Spawn(..)=>("spawn",None),
                Step::ExpiryRule(_,phase,_)=>("expiry",Some(*phase)),
                Step::Exit(_,phase,_)=>("exit",*phase),
                Step::EnterScene(..)=>("enter_scene",None),
                Step::EnterPhase(_,phase,_)=>("enter_phase",Some(*phase)),
                Step::Length(_,phase,_)=>("duration",Some(*phase)),
                Step::Deal(..)=>("deal",None),
                Step::Manual|Step::Expire(..)|Step::Choose|Step::Install|Step::SelectPhase|Step::FinishRules=>return None,
            };
            let mut signatures=step.signatures();
            let name=presented(signatures.next()?.0);
            let conditions=signatures.map(|(condition,_)|presented(condition)).collect::<Vec<_>>();
            let scene=presented(self.scene_label(step.scene()?));
            let mut access=Accesses::default();
            access.include(slot);
            Some(json!({"slot":index,"scene":scene,"phase_index":phase,"stage":stage,"name":name,
                "conditions":conditions,"reads":access.reads,"writes":access.writes,"structural":slot.writes_structure}))
        }).collect())
    }
}

#[derive(Default)]
struct Accesses {
    reads: BTreeSet<String>,
    writes: BTreeSet<String>,
}

impl Accesses {
    fn record(&mut self, write: bool, kind: &str, name: &str) {
        let to = if write {
            &mut self.writes
        } else {
            &mut self.reads
        };
        to.insert(format!("{kind}/{}", presented(name)));
    }

    fn include(&mut self, slot: &Slot) {
        for (column, mode) in &slot.columns {
            self.record(*mode == AccessMode::Write, "component", column.name);
        }
        // Keep explicit reads even where a later write or structural
        // barrier strengthens the dispatcher's permission on that column.
        for (_, signature) in slot.step.signatures() {
            for (column, mode) in signature.columns() {
                self.record(mode == AccessMode::Write, "component", column.name);
            }
            for reader in &signature.1 {
                self.record(false, "command", reader.name);
            }
            for parameter in &signature.0 {
                match parameter {
                    Parameter::Exclusive(_, value) => {
                        let kind = match value.kind {
                            Kind::Resource => "resource",
                            Kind::Writer => "writer",
                            Kind::EventWriter => "event",
                        };
                        self.record(value.write, kind, value.name);
                    }
                    Parameter::Input(_, map, _) => self.record(false, "input", map.name),
                    Parameter::Events(_, _, name) => self.record(false, "event", name),
                    Parameter::Phase(_, _, name) => self.record(false, "phase", name),
                    Parameter::Random(name) => self.record(true, "random", name),
                    Parameter::Query(..) | Parameter::Character(..) => (),
                    Parameter::Space
                    | Parameter::Space3d
                    | Parameter::Keep
                    | Parameter::Family
                    | Parameter::Content(_)
                    | Parameter::CharacterIdentity(_)
                    | Parameter::SpawnIdentity(_)
                    | Parameter::GlyphIdentity(_) => {
                        self.record(false, "context", parameter.name());
                    }
                    #[cfg(feature = "multiplayer")]
                    Parameter::ConfirmedOnly(name) => self.record(false, "confirmed", name),
                }
            }
        }
    }
}
