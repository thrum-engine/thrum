//! A publication reader retains membership, never a live world or a leased page.
use crate::data::Stored;
use std::collections::BTreeSet;
use thrum_core::sim::{PublicationPage, PublicationStamp, PublishedColumn};

/// The live slots with one component, ordered just as a full walk of the page.
/// A new world, a missed publication or a detached baseline requires a fresh walk.
pub(crate) struct PublishedMembers<T> {
    endpoint: Option<PublicationStamp>,
    slots: BTreeSet<u32>,
    kind: std::marker::PhantomData<fn() -> T>,
    visits: usize,
}

impl<T> Default for PublishedMembers<T> {
    fn default() -> Self {
        Self {
            endpoint: None,
            slots: BTreeSet::new(),
            kind: std::marker::PhantomData,
            visits: 0,
        }
    }
}

impl<T: crate::Component> PublishedMembers<T> {
    pub(crate) fn slots(&self) -> &BTreeSet<u32> {
        &self.slots
    }

    pub(crate) fn update<'a>(
        &mut self,
        page: &'a PublicationPage,
    ) -> PublishedColumn<'a, Stored<T>> {
        let column = page.bind::<Stored<T>>();
        if self
            .endpoint
            .as_ref()
            .is_some_and(|prev| prev.matches(page))
        {
            return column;
        }
        if !column.is_selected() {
            self.slots.clear();
        } else if self
            .endpoint
            .as_ref()
            .is_some_and(|prev| prev.precedes(page))
        {
            let dirt = page.dirty();
            let changed = dirt.component::<Stored<T>>();
            let structural = dirt.structural();
            self.visits = self
                .visits
                .saturating_add(changed.len())
                .saturating_add(structural.len());
            for &slot in changed.iter().chain(structural) {
                if page
                    .handle(slot)
                    .is_some_and(|h| column.current(h).is_some())
                {
                    self.slots.insert(slot);
                } else {
                    self.slots.remove(&slot);
                }
            }
        } else {
            self.slots.clear();
            let examined = column.visit(|handle, _, _| {
                self.slots.insert(handle.slot);
            });
            self.visits = self.visits.saturating_add(examined);
        }
        self.endpoint = Some(page.stamp());
        column
    }
}

#[cfg(all(test, not(thrum_flat)))]
mod inspection {
    impl<T: crate::Component> super::PublishedMembers<T> {
        pub(crate) fn visits(&self) -> usize {
            self.visits
        }
    }
}
