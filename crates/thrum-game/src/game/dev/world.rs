//! Everything that rules can read, in one reply, so that a tool can say what a change changed.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::TestGame;
use crate::Result;

/// The most entities one reply describes. A bigger world is a longer read than a picture takes.
const MOST_ENTITIES: usize = 512;

impl TestGame {
    /// The digest, every resource, and every entity with its components.
    pub(super) fn dev_world(&self) -> Result<Value> {
        let state = self.session.world().state();
        let resources: BTreeMap<_, _> = state
            .dev_resources()
            .map(|(value, _)| {
                Ok((
                    crate::names::presented(value.label()),
                    value.read_field(&[], &self.session.world().authority().layers)?,
                ))
            })
            .collect::<Result<_>>()?;
        let (entities, unread) = self.inspect_entities().snapshot(MOST_ENTITIES)?;
        Ok(json!({
            "digest": format!("{:016x}", self.digest()),
            "resources": resources,
            "entities": entities,
            "unread": unread,
        }))
    }
}
