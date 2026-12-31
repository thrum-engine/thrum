//! World snapshot capture, stable-id lookup index and registered world errors.

use std::hash::{DefaultHasher, Hash, Hasher};

use crate::{StableId, WorldEpoch};

use crate::sim::{
    component::{ComponentKey, ComponentSchemaId},
    dense_directory::DenseDirectory,
    schedule::SnapshotColumn,
};

pub(super) fn tick_index(component: usize, slot: usize, capacity: usize) -> usize {
    component * capacity + slot
}

#[derive(Clone, Copy)]
pub(super) struct CapturedSlot {
    pub(super) generation: u64,
    pub(super) stable: Option<StableId>,
    pub(super) structural_tick: u64,
}

pub(in crate::sim) struct WorldCapture {
    pub(super) epoch: WorldEpoch,
    pub(super) schema: Vec<ComponentSchemaId>,
    pub(super) types: Vec<ComponentKey>,
    pub(super) slots: Vec<CapturedSlot>,
    pub(super) columns: Vec<Box<dyn SnapshotColumn>>,
    pub(super) free: Vec<u32>,
    pub(super) change_ticks: Vec<u64>,
    pub(super) id_index_slots: Vec<Option<u32>>,
    pub(super) directory: Option<DenseDirectory>,
}

impl WorldCapture {
    pub(in crate::sim) fn hash_metadata(&self, hash: &mut impl Hasher) {
        self.epoch.hash(hash);
        self.schema.hash(hash);
        self.types.hash(hash);
        self.slots.len().hash(hash);
        for slot in &self.slots {
            slot.generation.hash(hash);
            slot.stable.hash(hash);
            slot.structural_tick.hash(hash);
        }
        self.free.hash(hash);
        self.change_ticks.hash(hash);
        self.columns.len().hash(hash);
        for column in &self.columns {
            column.hash_presence(hash);
        }
        self.id_index_slots.hash(hash);
        if let Some(directory) = &self.directory {
            directory.hash(hash);
        }
    }

    pub(in crate::sim) fn reserved_bytes(&self) -> usize {
        size_of::<Self>()
            + self.schema.capacity() * size_of::<ComponentSchemaId>()
            + self.types.capacity() * size_of::<ComponentKey>()
            + self.slots.capacity() * size_of::<CapturedSlot>()
            + self.free.capacity() * size_of::<u32>()
            + self.change_ticks.capacity() * size_of::<u64>()
            + self.id_index_slots.capacity() * size_of::<Option<u32>>()
            + self
                .directory
                .as_ref()
                .map_or(0, DenseDirectory::reserved_bytes)
            + self.columns.capacity() * size_of::<Box<dyn SnapshotColumn>>()
            + self
                .columns
                .iter()
                .map(|column| column.reserved_bytes())
                .sum::<usize>()
    }

    pub(in crate::sim) fn clone_independent(&self) -> Self {
        Self {
            epoch: self.epoch,
            schema: self.schema.clone(),
            types: self.types.clone(),
            slots: self.slots.clone(),
            columns: self
                .columns
                .iter()
                .map(|column| column.clone_box())
                .collect(),
            free: self.free.clone(),
            change_ticks: self.change_ticks.clone(),
            id_index_slots: self.id_index_slots.clone(),
            directory: self.directory.clone(),
        }
    }

    pub(in crate::sim) fn copy_from(&mut self, source: &Self) {
        assert_eq!(
            self.columns.len(),
            source.columns.len(),
            "same snapshot schema"
        );
        self.slots.clone_from(&source.slots);
        self.free.clone_from(&source.free);
        self.change_ticks.clone_from(&source.change_ticks);
        self.id_index_slots.clone_from(&source.id_index_slots);
        self.directory.clone_from(&source.directory);
        for (target, source) in self.columns.iter_mut().zip(&source.columns) {
            target.copy_from(source.as_ref());
        }
    }
}

pub(in crate::sim) struct IdIndex {
    pub(super) buckets: Vec<Option<(StableId, u32)>>,
    pub(super) mask: usize,
}

impl IdIndex {
    pub(in crate::sim) fn new(capacity: usize) -> Self {
        let count = capacity
            .checked_mul(2)
            .and_then(usize::checked_next_power_of_two)
            .expect("validated world capacity fits identity index")
            .max(1);
        Self {
            buckets: vec![None; count],
            mask: count - 1,
        }
    }

    pub(super) fn home(&self, id: StableId) -> usize {
        // This is a private lookup hint. Neither bucket layout nor hash values go on the wire.
        let mut hash = DefaultHasher::new();
        id.hash(&mut hash);
        usize::try_from(hash.finish() & u64::try_from(self.mask).expect("mask fits u64"))
            .expect("masked hash fits usize")
    }

    pub(in crate::sim) fn get(&self, id: StableId) -> Option<u32> {
        let mut bucket = self.home(id);
        loop {
            match self.buckets[bucket] {
                Some((found, slot)) if found == id => return Some(slot),
                None => return None,
                _ => bucket = (bucket + 1) & self.mask,
            }
        }
    }

    pub(in crate::sim) fn clear(&mut self) {
        self.buckets.fill(None);
    }

    pub(in crate::sim) fn insert(&mut self, id: StableId, slot: u32) {
        let mut bucket = self.home(id);
        while self.buckets[bucket].is_some() {
            bucket = (bucket + 1) & self.mask;
        }
        self.buckets[bucket] = Some((id, slot));
    }

    pub(in crate::sim) fn remove(&mut self, id: StableId) {
        let mut hole = self.home(id);
        while self.buckets[hole].is_some_and(|(key, _)| key != id) {
            hole = (hole + 1) & self.mask;
        }
        let mut next = (hole + 1) & self.mask;
        while let Some((key, slot)) = self.buckets[next] {
            let home = self.home(key);
            if ((hole.wrapping_sub(home)) & self.mask) < ((next.wrapping_sub(home)) & self.mask) {
                self.buckets[hole] = Some((key, slot));
                hole = next;
            }
            next = (next + 1) & self.mask;
        }
        self.buckets[hole] = None;
    }
}

/// Expected setup, identity or component failure. A rejected spawn changes no
/// world state; callers validate a whole command batch before applying it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RegisteredWorldError {
    /// A staged profile authority resource would store a non-finite number.
    NonFiniteResource,
    /// A profile component would store a non-finite number.
    NonFinite {
        /// Durable component identity.
        schema: ComponentSchemaId,
        /// Logical slot of the invalid value.
        slot: u32,
    },
    /// Capacity is outside the slot address range or no free slot remains.
    Capacity,
    /// Stable identity already belongs to a live entity.
    DuplicateId,
    /// A handle is stale, retired or from another world epoch.
    InvalidHandle,
    /// A game attempted to use a type absent from setup registration.
    UnregisteredComponent,
    /// A spawn attempted to add a component type twice.
    DuplicateComponent,
    /// The checked entity does not contain this registered component.
    MissingComponent,
    /// Capture and receiver have different generations, capacity or schema.
    SnapshotMismatch,
    /// A typed access token belongs to another compiled runtime.
    WrongRuntime,
    /// A prepared read belongs to another compiled system callback.
    WrongSystem,
}

/// Human-readable refusal at the registered-world boundary.
impl std::fmt::Display for RegisteredWorldError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NonFiniteResource => {
                f.write_str("authority resources would store a non-finite profile number")
            }
            Self::NonFinite { schema, slot } => write!(
                f,
                "component {} at slot {slot} would store a non-finite profile number",
                schema.0
            ),
            Self::Capacity => {
                f.write_str("Capacity is outside the slot address range or no free slot remains")
            }
            Self::DuplicateId => f.write_str("Stable identity already belongs to a live entity"),
            Self::InvalidHandle => {
                f.write_str("A handle is stale, retired or from another world epoch")
            }
            Self::UnregisteredComponent => {
                f.write_str("A game attempted to use a type absent from setup registration")
            }
            Self::DuplicateComponent => {
                f.write_str("A spawn attempted to add a component type twice")
            }
            Self::MissingComponent => {
                f.write_str("The checked entity does not contain this registered component")
            }
            Self::SnapshotMismatch => {
                f.write_str("Capture and receiver have different generations, capacity or schema")
            }
            Self::WrongRuntime => {
                f.write_str("A typed access token belongs to another compiled runtime")
            }
            Self::WrongSystem => {
                f.write_str("A prepared read belongs to another compiled system callback")
            }
        }
    }
}

impl std::error::Error for RegisteredWorldError {}

