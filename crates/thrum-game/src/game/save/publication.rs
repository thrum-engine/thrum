//! Read access to a save directory as of the last accepted publication.
use crate::{Error, Result, SaveStatus, Slot, definition::save::SlotBytes, save::slot_key};
use std::{any::TypeId, collections::BTreeMap, sync::Arc};

/// A viewer borrows a read-only publication. It cannot reach a file, an async
/// writer, a validation callback on the world, or undo storage.
#[derive(Default)]
pub(crate) struct SaveView {
    slots: Arc<Slots>,
    allowed: Vec<TypeId>,
}

impl SaveView {
    pub(super) fn publish(&mut self, slots: &Arc<Slots>) {
        self.slots.clone_from(slots);
        self.allowed.clear();
    }
    pub(in crate::game) fn permit(&mut self, kind: TypeId) {
        self.allowed.push(kind);
    }
    pub(crate) fn allowed(&self, kind: TypeId) -> bool {
        self.allowed.contains(&kind)
    }
    pub(crate) fn slot_bytes(&self, slot: Slot) -> Result<Option<&SlotBytes>> {
        self.slots.read(slot)
    }
    pub(crate) fn status(&self, slot: Slot) -> SaveStatus {
        self.slots
            .status
            .get(slot.name())
            .cloned()
            .unwrap_or_default()
    }
}

/// A change copies the directory only if a viewer still has the previous publication.
#[derive(Default, Clone)]
pub(super) struct Slots {
    pub(super) bytes: BTreeMap<String, Arc<SlotBytes>>,
    pub(super) errors: BTreeMap<String, String>,
    pub(super) status: BTreeMap<String, SaveStatus>,
    pub(super) unavailable: Option<String>,
}

impl Slots {
    pub(super) fn revert(&mut self, name: &str, previous: Option<Arc<SlotBytes>>) {
        if let Some(bytes) = previous {
            self.bytes.insert(slot_key(name).into_owned(), bytes);
        } else {
            self.bytes.remove(slot_key(name).as_ref());
        }
    }
    pub(super) fn read(&self, slot: Slot) -> Result<Option<&SlotBytes>> {
        slot.check()?;
        let key = slot_key(slot.name());
        if let Some(value) = self.bytes.get(key.as_ref()) {
            return Ok(Some(value.as_ref()));
        }
        if let Some(message) = self.errors.get(key.as_ref()).or(self.unavailable.as_ref()) {
            return Err(Error::invalid(slot.name(), message));
        }
        Ok(None)
    }
}
