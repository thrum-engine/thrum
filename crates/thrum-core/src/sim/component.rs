//! A registered component's identities and the source it can inspect.
//! Snapshot and publication callbacks see just the selected storage and its row mapping.

use std::{
    any::TypeId,
    sync::atomic::{AtomicU64, Ordering},
};

use super::{
    column_store::{StorageColumn, TypedStore},
    dense_directory::DenseDirectory,
    live_words::LiveWords,
};

/// Process-local identity of a registered component type. Stable game schema
/// identities for saves and wire data are separate from this scheduler key.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ComponentKey(TypeId);

impl ComponentKey {
    /// Identify one game-owned component type for conflict detection.
    pub fn of<T: 'static>() -> Self {
        Self(TypeId::of::<T>())
    }
}

/// Stable game-assigned schema identity, distinct from process-local `TypeId`.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct ComponentSchemaId(pub u128);

/// How many slots a world has looked at one by one, for the tests that hold it to what changed.
#[derive(Default)]
pub(super) struct Looked(AtomicU64);

impl Looked {
    pub(super) fn at(&self, slots: usize) {
        self.0.fetch_add(slots as u64, Ordering::Relaxed);
    }

    pub(super) fn count(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

#[derive(Clone, Copy)]
pub(super) struct ColumnSource<'a> {
    storage: &'a dyn StorageColumn,
    directory: Option<&'a DenseDirectory>,
}

impl<'a> ColumnSource<'a> {
    pub(super) fn new(
        storage: &'a dyn StorageColumn,
        directory: Option<&'a DenseDirectory>,
    ) -> Self {
        Self { storage, directory }
    }

    pub(super) fn typed<T: Send + Sync + 'static>(&self) -> &'a TypedStore<T> {
        self.storage
            .as_any()
            .downcast_ref::<TypedStore<T>>()
            .expect("registered storage column type")
    }

    pub(super) fn row_of_slot(&self, slot: u32) -> usize {
        self.directory
            .map_or(slot as usize, |directory| directory.row_of(slot as usize))
    }

    pub(super) fn slot_at_row(&self, row: usize) -> usize {
        self.directory
            .map_or(row, |directory| directory.slot_at(row))
    }
}

/// A capture or digest also needs the logical slot order. Keep that traversal
/// state out of per-row validation and out of the publication page.
pub(super) struct OrderedColumn<'a> {
    pub(super) source: ColumnSource<'a>,
    pub(super) capacity: usize,
    pub(super) live: usize,
    pub(super) live_slots: &'a LiveWords,
    pub(super) looked: &'a Looked,
}

impl OrderedColumn<'_> {
    /// Visit the slot and the row of each value of a component, from the lowest slot up.
    pub(super) fn visit_present(&self, mut visit: impl FnMut(usize, usize)) {
        let column = self.source.storage;
        let Some(directory) = self.source.directory else {
            for (word, &bits) in column.presence().iter().enumerate() {
                let mut bits = bits;
                self.looked.at(bits.count_ones() as usize);
                while bits != 0 {
                    let slot = word * 64 + bits.trailing_zeros() as usize;
                    bits &= bits - 1;
                    visit(slot, slot);
                }
            }
            return;
        };
        self.looked.at(self.live);
        for slot in self.live_slots.slots() {
            let row = directory.row_of(slot);
            if column.present(row) {
                visit(slot, row);
            }
        }
    }
}
