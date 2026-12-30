//! A save has three names. Its portable lookup ignores ASCII case, its receipts
//! use the spelling admitted from the game, and writes keep the actual name
//! discovered in the directory or in IndexedDB.
use crate::{Error, Result, definition::save::Slot};
use std::{
    borrow::Cow,
    collections::{BTreeMap, btree_map::Entry},
    sync::Arc,
};

pub(crate) fn slot_key(name: &str) -> Cow<'_, str> {
    if name.bytes().any(|byte| byte.is_ascii_uppercase()) {
        Cow::Owned(name.to_ascii_lowercase())
    } else {
        Cow::Borrowed(name)
    }
}

#[derive(Default)]
pub(crate) struct SlotFiles {
    /// None means two different stored entries claimed the same portable name.
    stored: BTreeMap<String, Option<Arc<str>>>,
    /// Authoring one slot under two spellings could otherwise split its status and retries.
    authors: BTreeMap<String, &'static str>,
}

pub(crate) struct Destination {
    slot: Slot,
    pub(super) stored: Arc<str>,
}

impl Destination {
    pub(crate) const fn name(&self) -> &'static str {
        self.slot.name()
    }
}

fn conflict(name: &str) -> Error {
    Error::invalid(
        name,
        "more than one file has this save slot name ignoring case",
    )
}

impl SlotFiles {
    pub(crate) fn discover(&mut self, name: &str, stored: &str) -> Result {
        match self.stored.entry(name.to_ascii_lowercase()) {
            Entry::Vacant(free) => {
                free.insert(Some(stored.into()));
                Ok(())
            }
            // A handoff can carry a first write the directory did not yet contain.
            Entry::Occupied(known) if known.get().as_deref() == Some(stored) => Ok(()),
            Entry::Occupied(mut taken) => {
                taken.insert(None);
                Err(conflict(name))
            }
        }
    }

    pub(crate) fn check(&self, slot: Slot) -> Result {
        slot.check()?;
        let key = slot_key(slot.name());
        if matches!(self.stored.get(key.as_ref()), Some(None)) {
            return Err(conflict(slot.name()));
        }
        if let Some(&known) = self.authors.get(key.as_ref())
            && known != slot.name()
        {
            return Err(Error::invalid(
                slot.name(),
                format!("this save slot is already named {known}"),
            ));
        }
        Ok(())
    }

    /// The first admission decides the game spelling, even if the first write fails.
    pub(crate) fn claim(&mut self, slot: Slot) -> Result<Destination> {
        self.check(slot)?;
        let key = slot_key(slot.name());
        let first = !self.authors.contains_key(key.as_ref());
        if first {
            self.authors.insert(key.to_string(), slot.name());
        }
        let stored = if let Some(Some(path)) = self.stored.get(key.as_ref()) {
            Arc::clone(path)
        } else {
            #[cfg(not(target_arch = "wasm32"))]
            let path: Arc<str> = format!("{}.save", slot.name()).into();
            #[cfg(all(thrum_play, target_arch = "wasm32"))]
            let path: Arc<str> = super::browser_keys::fresh(slot.name()).into();
            #[cfg(all(not(thrum_play), target_arch = "wasm32"))]
            let path: Arc<str> = slot.name().into();
            self.stored
                .insert(key.into_owned(), Some(Arc::clone(&path)));
            path
        };
        Ok(Destination { slot, stored })
    }

    /// A build can be replaced while its first write is waiting. The directory
    /// might not list that file yet, and its receipt belongs to the original slot.
    #[cfg(any(
        test,
        all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_arch = "wasm32")
        )
    ))]
    pub(crate) fn pending<'a>(&self, slots: impl Iterator<Item = &'a String>) -> Self {
        let mut next = Self::default();
        for name in slots {
            let key = slot_key(name);
            if let Some(Some(path)) = self.stored.get(key.as_ref())
                && let Some(&author) = self.authors.get(key.as_ref())
            {
                next.stored.insert(key.to_string(), Some(Arc::clone(path)));
                next.authors.insert(key.into_owned(), author);
            }
        }
        next
    }

    /// The backend reports the actual stem or key, not necessarily the authored spelling.
    pub(crate) fn receipt(&self, name: String) -> String {
        match self.authors.get(slot_key(&name).as_ref()) {
            Some(&author) if author != name => author.into(),
            _ => name,
        }
    }
}
