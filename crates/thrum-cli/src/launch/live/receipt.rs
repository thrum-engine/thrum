//! What the host may already have installed before we got a complete
//! receipt. A refused write cannot settle an earlier one. A revert must
//! reach the host even when it matches the last confirmed files exactly.

use crate::{Result, launch::changes::Plan, tools_page::Bridge};
use serde_json::Value;
use std::{collections::BTreeSet, time::Duration};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Write {
    Program,
    Content,
    World,
    Shaders,
    Effects,
}

#[derive(Default)]
pub(in crate::launch) struct Unconfirmed(BTreeSet<Write>);

impl Unconfirmed {
    pub(super) fn any(&self) -> bool {
        !self.0.is_empty()
    }

    pub(super) fn confirmed(&mut self) {
        self.0.clear();
    }

    pub(super) fn sent(&mut self, write: Write) {
        self.0.insert(write);
    }

    pub(super) fn plan(&self, mut saved: Plan) -> Plan {
        for write in &self.0 {
            match write {
                Write::Program => saved.code = true,
                Write::Content => saved.content = true,
                Write::World => {
                    saved.world = true;
                    saved.content = true;
                }
                Write::Shaders => saved.shaders = true,
                Write::Effects => saved.effects = true,
            }
        }
        saved
    }

    pub(super) fn request(&mut self, write: Write, bridge: &Bridge, query: Value) -> Result<Value> {
        self.reply(write, bridge.reload_request(query, Duration::from_secs(20)))
    }

    pub(super) fn reply(&mut self, write: Write, answer: Result<Value>) -> Result<Value> {
        // A definite refusal leaves this output in place. A lost reply
        // cannot tell us whether the write reached the game.
        if let Ok(refused) = &answer
            && refused.get("error").is_some()
        {
            return Err(refused.to_string().into());
        }
        self.sent(write);
        Ok(answer?["result"].clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn only_a_complete_receipt_settles_successful_or_uncertain_writes() {
        let mut pending = Unconfirmed::default();
        let refused = || Ok(json!({"error":"refused"}));
        assert!(pending.reply(Write::Content, refused()).is_err());
        assert!(!pending.any());
        pending
            .reply(Write::World, Ok(json!({"result":true})))
            .unwrap();
        assert!(
            pending
                .reply(Write::Effects, Err("no reply".into()))
                .is_err()
        );
        assert!(pending.reply(Write::Shaders, refused()).is_err());
        let again = pending.plan(Plan::default());
        assert!(again.world && again.content && again.effects);
        assert!(!again.shaders && !again.code);
        pending.confirmed();
        assert!(!pending.any());
    }
}
