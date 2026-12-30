//! A stable identity with no access to a world or its edits.
pub(crate) mod family;
use std::fmt;
use thrum_core::StableId;

/// The handle for one spawned entity.
///
/// It prints as the tools write it, so what a game prints can be asked for with `entity`.
/// ```
/// use thrum::Entity;
/// fn remember(entity: Entity) -> Option<Entity> { Some(entity) }
/// ```
#[derive(thrum_derive::Data, Copy, Eq, Hash, PartialOrd, Ord)]
#[thrum_schema("thrum::Entity", "entity")]
#[data(own_debug)]
#[data(codec = Self)]
pub struct Entity(pub(crate) u128);

impl fmt::Display for Entity {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "{:x}", self.0)
    }
}

impl fmt::Debug for Entity {
    fn fmt(&self, output: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(output, "Entity({:x})", self.0)
    }
}

impl Entity {
    pub(crate) fn stable(self) -> StableId {
        StableId(self.0)
    }
}
