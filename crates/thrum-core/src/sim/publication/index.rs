//! A single incremental reverse lookup for the consumer of a stream of snapshots.
//! An inspector can make a detached page without retaining a lease from that stream.

use std::sync::Arc;

use super::{
    ErasedPublicationColumn, PublicationColumn, PublicationColumns, PublicationPage,
    SelectedColumn, StructuralChange,
};
use crate::{Handle, StableId, sim::column_world::IdIndex};

/// The only reverse identity table needed across all views of this publication.
/// Ordinary advances cost the number of net spawns and despawns. Jumping over an
/// intermediate publication or replacing the world rebuilds from live slots.
pub struct PublicationIndex {
    page: Arc<PublicationPage>,
    slots: IdIndex,
}

impl PublicationIndex {
    /// Build a table from a complete, possibly non-initial snapshot.
    pub fn new(page: Arc<PublicationPage>) -> Self {
        let mut slots = IdIndex::new(page.slot_capacity());
        page.visit(|handle, id| slots.insert(id, handle.slot));
        Self { page, slots }
    }

    /// The page to which all returned handles belong.
    pub fn page(&self) -> &PublicationPage {
        &self.page
    }

    /// Translate a durable name to a generation-checked address at this endpoint.
    pub fn handle(&self, id: StableId) -> Option<Handle> {
        let slot = self.slots.get(id)?;
        self.page.handle(slot)
    }

    /// Move every reader to the next published address space together.
    /// Returns the number of identities visited, including both ends of a reuse.
    pub fn advance(&mut self, next: Arc<PublicationPage>) -> usize {
        if Arc::ptr_eq(&self.page, &next) {
            return 0;
        }
        if !Arc::ptr_eq(&self.page.lineage, &next.lineage)
            || next.source_endpoint() != Some((self.page.id(), self.page.timeline()))
        {
            *self = Self::new(next);
            return self.page.len();
        }
        let changes = next.structural_events();
        // An identity can move to a lower slot. Retire the entire old set before
        // inserting again, independent of the order of the changed slots.
        for change in changes {
            if let StructuralChange::Despawn(handle) = *change
                && let Some(id) = self.page.stable_id(handle.slot)
            {
                self.slots.remove(id);
            }
        }
        for change in changes {
            if let StructuralChange::Spawn(handle) = *change
                && let Some(id) = next.stable_id(handle.slot)
            {
                self.slots.insert(id, handle.slot);
            }
        }
        let count = changes.len();
        self.page = next;
        count
    }
}

impl<T: PartialEq + Send + Sync + 'static> PublicationColumn<T> {
    pub(super) fn detached_values(&self) -> Box<dyn ErasedPublicationColumn> {
        let copy = |rows: &Vec<Option<T>>| {
            rows.iter()
                .map(|row| row.as_ref().map(self.snapshot))
                .collect()
        };
        Box::new(Self {
            current: copy(&self.current),
            capacity: self.capacity,
            previous: self.previous.as_ref().map(copy),
            override_words: self.override_words.clone(),
            override_index: super::WordIndex::default(),
            prior_slots: self.prior_slots.clone(),
            snapshot: self.snapshot,
            nested_bytes: self.nested_bytes,
            chunk_work: Vec::new(),
        })
    }
}

impl PublicationPage {
    /// Copy the selected current and previous components with the registry's
    /// snapshot functions. The result is independent of every ring slot. To
    /// look up names on demand, pass the copy to [`PublicationIndex::new`].
    #[must_use]
    pub fn detach_owned(&self) -> Self {
        let columns = PublicationColumns {
            selected: self
                .columns
                .selected
                .iter()
                .map(|column| SelectedColumn {
                    key: column.key,
                    component: column.component,
                    values: column.values.detach(),
                })
                .collect(),
            directory: self.columns.directory.clone(),
            capacity: self.columns.capacity,
        };
        Self {
            columns,
            lineage: Arc::clone(&self.lineage),
            id: self.id,
            timeline: self.timeline,
            previous_id: self.previous_id,
            ids: self.ids.clone(),
            generations: self.generations.clone(),
            live_words: self.live_words.clone(),
            pair_valid: self.pair_valid.clone(),
            identities: Vec::new(),
            scratch_words: Vec::new(),
            work: super::WordIndex::default(),
            candidates: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            endpoint: Vec::new(),
            #[cfg(not(target_arch = "wasm32"))]
            pair: Vec::new(),
            dirty: self.dirty.clone(),
            events: self.events.clone(),
            live: self.live,
            initialized: true,
            baseline: self.baseline,
            patch_source: self.patch_source,
            source_endpoint: self.source_endpoint,
            parallel_columns: self.parallel_columns,
            #[cfg(debug_assertions)]
            columns_resolved: std::sync::atomic::AtomicUsize::new(0),
        }
    }
}
