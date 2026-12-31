//! Rule-facing read, transaction, barrier and permit handles issued by the runtime.

use std::{error::Error, marker::PhantomData};

use crate::{Handle, StableId};

use super::dirty::DirectDirty;
use crate::sim::{
    access::WritePermit,
    column_store::TypedStore,
    column_world::{
        ChunkedVisit, ColumnWorld, PreparedRead2, RegisteredWorldError, WorldUndo,
    },
    component::ComponentKey,
    dispatch::Executor,
    schedule::{AccessMode, Schedule, ScheduleError, SystemId},
    snapshot_ring::DirtyPage,
};

/// Exclusive interval between applying an ordered rule’s structural edits
/// and checking its invariants. No row projection can cross this interval.
pub struct RuleBarrier<'a> {
    pub(super) world: &'a mut ColumnWorld,
    pub(super) undo: &'a mut WorldUndo,
    pub(super) dirty: &'a mut DirectDirty,
    pub(super) nonce: u64,
    pub(super) system: SystemId,
}
impl RuleBarrier<'_> {
    /// The system whose edits have just been applied.
    pub fn system_id(&self) -> SystemId {
        self.system
    }

    /// The resulting tentative world, with the same read permissions as the rule.
    pub fn read(&self) -> WorldRead<'_> {
        WorldRead {
            world: self.world,
            nonce: self.nonce,
            system: Some(self.system),
        }
    }

    /// Replace a dependent value through this rule’s write permit. The original
    /// value and its change tick participate in ordinary rollback and rewind.
    ///
    /// # Errors
    /// The permit, handle, component presence or value is invalid.
    pub fn replace<T: PartialEq + crate::profile::StateEncode + Send + Sync + 'static>(
        &mut self,
        permit: &WritePermit<T>,
        handle: Handle,
        value: T,
    ) -> Result<(), RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if permit.system != self.system {
            return Err(RegisteredWorldError::WrongSystem);
        }
        self.world
            .with_index::<T, _>(permit.component, handle, |_| ())?;
        self.world.apply_rule_column(
            permit.component,
            [(handle, value)],
            self.undo,
            self.dirty,
            crate::profile::StateEncode::is_finite,
        )
    }
}

/// Checked immutable access to committed game components.
#[derive(Clone, Copy)]
pub struct WorldRead<'a> {
    pub(super) world: &'a ColumnWorld,
    pub(super) nonce: u64,
    pub(super) system: Option<SystemId>,
}

/// Tentative typed writes for one declared system. The runtime retains
/// preimages and publishes change ticks only after the whole tick succeeds.
pub struct WorldTxn<'a> {
    pub(super) world: &'a mut ColumnWorld,
    pub(super) undo: &'a mut WorldUndo,
    pub(super) dirty: &'a mut DirectDirty,
    pub(super) query_exclusions: &'a mut QueryExclusions,
    pub(super) nonce: u64,
    pub(super) system: SystemId,
}

/// Prepared storage-order access to distinct `&mut T` and `&U` columns.
pub struct WriteRead2<T: Clone + Send + Sync + 'static, U: Send + Sync + 'static> {
    pub(super) first: usize,
    pub(super) second: usize,
    pub(super) nonce: u64,
    pub(super) system: SystemId,
    pub(super) marker: PhantomData<(T, U)>,
}

impl<T: Clone + Send + Sync + 'static, U: Send + Sync + 'static> Copy for WriteRead2<T, U> {}

impl<T: Clone + Send + Sync + 'static, U: Send + Sync + 'static> Clone for WriteRead2<T, U> {
    fn clone(&self) -> Self {
        *self
    }
}

impl WorldTxn<'_> {
    /// The registered callback bound to this transaction view.
    pub fn system_id(&self) -> SystemId {
        self.system
    }

    /// Read the tentative world as seen by this system.
    pub fn read(&self) -> WorldRead<'_> {
        WorldRead {
            world: self.world,
            nonce: self.nonce,
            system: Some(self.system),
        }
    }

    /// Read a checked component under this system's declared read permit.
    ///
    /// # Errors
    ///
    /// The permit is foreign, the handle is stale, or the component is absent.
    pub fn with<T: Send + Sync + 'static, R>(
        &self,
        permit: &ReadPermit<T>,
        handle: Handle,
        read: impl FnOnce(&T) -> R,
    ) -> Result<R, RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if permit.system != self.system {
            return Err(RegisteredWorldError::WrongSystem);
        }
        self.world.with(handle, read)
    }

    /// Tentatively insert or replace one checked component under this system's
    /// declared write permit. A refused tick restores its first preimage.
    ///
    /// # Errors
    ///
    /// The permit is foreign or the entity handle is stale.
    pub fn put<T: Clone + PartialEq + Send + Sync + 'static>(
        &mut self,
        permit: &WritePermit<T>,
        handle: Handle,
        value: T,
    ) -> Result<bool, RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if permit.system != self.system {
            return Err(RegisteredWorldError::WrongSystem);
        }
        self.world
            .put_tentative(permit.component, handle, value, self.undo, self.dirty)
    }

    /// Live entities in the committed world this transaction edits.
    pub fn len(&self) -> usize {
        self.world.len()
    }

    /// Whether the committed world has no live entity.
    pub fn is_empty(&self) -> bool {
        self.world.len() == 0
    }

    /// Visit indexed rows except for selected logical slots in word-aligned
    /// storage chunks. Chunks are independent: under a non-serial executor
    /// they run on the world's crew, and serial runs execute the same chunk code
    /// on the caller in storage order. Callbacks share the context immutably
    /// and must not depend on row order. Other chunks may keep writing after
    /// one refuses; returning the earliest chunk's error refuses the tick, and
    /// the abort restores every tentative write. A system must not swallow it.
    /// Returns the changed row count and how many chunks ran on the pool.
    ///
    /// # Errors
    ///
    /// The game callback refuses one selected row. Return the error to refuse
    /// the tick: writes made before the refusal are restored only by the abort.
    ///
    /// # Panics
    ///
    /// The query is foreign or an excluded slot is out of range.
    pub fn visit_chunked_indexed<
        T: Clone + Send + Sync + 'static,
        U: Send + Sync + 'static,
        C: Sync,
        E: Send,
    >(
        &mut self,
        query: &WriteRead2<T, U>,
        executor: Executor,
        context: &C,
        exclude: impl FnOnce(&C, &mut dyn FnMut(usize)),
        select: impl Fn(&C, Handle, StableId, &T, &U) -> bool + Sync,
        visit: impl Fn(&C, Handle, StableId, &mut T, &U) -> Result<bool, E> + Sync,
    ) -> Result<ChunkedVisit, E> {
        assert_eq!(query.nonce, self.nonce, "query belongs to another runtime");
        assert_eq!(query.system, self.system, "query belongs to another system");
        self.query_exclusions.clear();
        exclude(context, &mut |slot| {
            let row = self
                .world
                .row_of_slot(u32::try_from(slot).expect("validated slot"));
            self.query_exclusions.mark(row);
        });
        let result = self.world.visit_mut2_chunked(
            query.first,
            query.second,
            &self.query_exclusions.words,
            executor,
            self.undo,
            self.dirty,
            context,
            select,
            visit,
        );
        self.query_exclusions.clear();
        result
    }
}

/// Checked live slot borrowed from one immutable authority view.
#[derive(Clone, Copy)]
pub struct LiveSlot<'a> {
    handle: Handle,
    id: StableId,
    nonce: u64,
    guard: PhantomData<&'a ColumnWorld>,
}

impl LiveSlot<'_> {
    /// Current checked handle.
    pub fn handle(self) -> Handle {
        self.handle
    }

    /// Stable identity at this live slot.
    pub fn stable_id(self) -> StableId {
        self.id
    }
}

/// Read-only registered column bound once to a checked authority view.
pub struct ColumnRead<'a, T: Send + Sync + 'static> {
    pub(super) column: &'a TypedStore<T>,
    pub(super) world: &'a ColumnWorld,
    nonce: u64,
}

impl<T: Send + Sync + 'static> ColumnRead<'_, T> {
    /// Read a component at a live slot from the same runtime.
    ///
    /// # Errors
    ///
    /// The slot belongs to another runtime.
    pub fn get(&self, slot: LiveSlot<'_>) -> Result<Option<&T>, RegisteredWorldError> {
        if slot.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        Ok(self.column.get(self.world.row_of_slot(slot.handle.slot)))
    }

    /// Read a physical slot in a page capture after the column's permit has
    /// been checked at binding. Absence also covers a despawned slot.
    pub fn at_slot(&self, slot: u32) -> Option<&T> {
        if slot as usize >= self.world.capacity() {
            return None;
        }
        self.column.get(self.world.row_of_slot(slot))
    }
}

impl WorldRead<'_> {
    pub(super) fn check<T: Send + Sync + 'static>(
        &self,
        permit: &ReadPermit<T>,
    ) -> Result<(), RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if self.system.is_some_and(|system| system != permit.system) {
            return Err(RegisteredWorldError::WrongSystem);
        }
        Ok(())
    }

    /// Number of logical slots, including vacant and retired slots.
    pub fn capacity(&self) -> usize {
        self.world.capacity()
    }

    /// Resolve one live physical slot without exposing its storage row.
    pub fn live_at_slot(&self, slot: u32) -> Option<LiveSlot<'_>> {
        let (handle, id) = self.world.live_at_slot(slot)?;
        Some(LiveSlot {
            handle,
            id,
            nonce: self.nonce,
            guard: PhantomData,
        })
    }

    /// Resolve a live handle's physical row for this callback's scoped loans.
    ///
    /// # Errors
    ///
    /// The handle is stale or belongs to another epoch.
    pub fn physical_row(&self, handle: Handle) -> Result<usize, RegisteredWorldError> {
        self.world.stable_id(handle)?;
        Ok(self.world.row_of_slot(handle.slot))
    }

    /// Check whether this live entity has a registered component of the given key.
    /// Used to validate overlapping query projections before lending values.
    pub fn has_component(&self, handle: Handle, key: ComponentKey) -> bool {
        self.world.has_component(handle, key)
    }

    /// Bind one declared component column for repeated checked reads.
    ///
    /// # Errors
    ///
    /// The permit belongs to another runtime or callback.
    pub fn column<T: Send + Sync + 'static>(
        &self,
        permit: &ReadPermit<T>,
    ) -> Result<ColumnRead<'_, T>, RegisteredWorldError> {
        self.check(permit)?;
        Ok(ColumnRead {
            column: self.world.column_at(permit.component),
            world: self.world,
            nonce: self.nonce,
        })
    }

    /// Resolve a stable identity at this committed endpoint.
    pub fn handle(&self, id: StableId) -> Option<Handle> {
        self.world.handle(id)
    }

    /// Resolve one checked handle to its stable identity.
    ///
    /// # Errors
    ///
    /// The handle is stale or from another world epoch.
    pub fn stable_id(&self, handle: Handle) -> Result<StableId, RegisteredWorldError> {
        self.world.stable_id(handle)
    }

    /// Read a registered component through a checked handle.
    ///
    /// # Errors
    ///
    /// The handle is stale, the component is absent or its type is unregistered.
    pub fn with<T: Send + Sync + 'static, R>(
        &self,
        permit: &ReadPermit<T>,
        handle: Handle,
        read: impl FnOnce(&T) -> R,
    ) -> Result<R, RegisteredWorldError> {
        self.check(permit)?;
        self.world.with_index(permit.component, handle, read)
    }
}

/// Checked access for one system. Installers of typed component columns need
/// the schedule and column keys, without access to the game's tick authority.
#[derive(Clone, Copy)]
pub struct SystemPermits<'a> {
    pub(super) system: SystemId,
    pub(super) schedule: &'a Schedule,
    pub(super) world: &'a ColumnWorld,
    pub(super) nonce: u64,
}

impl SystemPermits<'_> {
    fn index<T: Send + Sync + 'static>(&self, mode: AccessMode) -> Result<usize, RuntimeError> {
        let key = ComponentKey::of::<T>();
        if !self.schedule.permits(self.system, key, mode) {
            return Err(RuntimeError::UndeclaredAccess);
        }
        self.world
            .component_index(key)
            .ok_or(RuntimeError::UndeclaredAccess)
    }

    /// Grant a typed sparse read only when declared in the compiled schedule.
    ///
    /// # Errors
    ///
    /// The system did not declare access to this registered component.
    pub fn read_permit<T: Send + Sync + 'static>(&self) -> Result<ReadPermit<T>, RuntimeError> {
        Ok(ReadPermit {
            marker: PhantomData,
            nonce: self.nonce,
            system: self.system,
            component: self.index::<T>(AccessMode::Read)?,
        })
    }

    /// Grant a typed sparse edit only when it appears in the compiled schedule.
    ///
    /// # Errors
    ///
    /// The system did not declare a write to this registered component.
    pub fn write_permit<T: Send + Sync + 'static>(&self) -> Result<WritePermit<T>, RuntimeError> {
        Ok(WritePermit {
            marker: PhantomData,
            nonce: self.nonce,
            system: self.system,
            component: self.index::<T>(AccessMode::Write)?,
        })
    }
}

/// Compile-checked permission to read one registered component.
pub struct ReadPermit<T: Send + Sync + 'static> {
    pub(super) marker: PhantomData<T>,
    pub(super) nonce: u64,
    pub(super) system: SystemId,
    pub(super) component: usize,
}

impl<T: Send + Sync + 'static> ReadPermit<T> {
    /// Component and structural slots accumulated for this bound publication
    /// read. The dirty view must come from the same runtime callback.
    pub fn changed_slots<'a>(&self, dirty: DirtyPage<'a>) -> impl Iterator<Item = u32> + 'a {
        dirty.component_slots(self.component)
    }
}

/// Reusable storage-order read of two registered components.
pub struct Read2<T: Send + Sync + 'static, U: Send + Sync + 'static> {
    pub(super) query: PreparedRead2<T, U>,
    pub(super) nonce: u64,
    pub(super) system: SystemId,
}

impl<T: Send + Sync + 'static, U: Send + Sync + 'static> Read2<T, U> {
    /// Visit matching entities with checked handles and stable identities.
    ///
    /// # Panics
    ///
    /// The query was prepared for another runtime instance.
    pub fn visit(&mut self, world: &WorldRead<'_>, visit: impl FnMut(Handle, StableId, &T, &U)) {
        assert_eq!(self.nonce, world.nonce, "query belongs to another runtime");
        assert!(world.system.is_none_or(|system| system == self.system));
        self.query.visit(world.world, visit);
    }

    /// Visit matching entities in stable physical-slot order. Use this for
    /// order-sensitive event emission or accumulation that must replay exactly.
    ///
    /// # Panics
    ///
    /// The query was prepared for another runtime instance.
    pub fn visit_canonical(
        &self,
        world: &WorldRead<'_>,
        visit: impl FnMut(Handle, StableId, &T, &U),
    ) {
        assert_eq!(self.nonce, world.nonce, "query belongs to another runtime");
        assert!(world.system.is_none_or(|system| system == self.system));
        world.world.visit_canonical(visit);
    }
}

/// Setup, access or checked-world refusal before a game tick commits.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RuntimeError {
    /// A component or identity operation failed without changing committed state.
    World(RegisteredWorldError),
    /// System declarations could not form a valid schedule.
    Schedule(ScheduleError),
    /// A query or edit was requested without declared component access.
    UndeclaredAccess,
    /// Initial seeding was attempted after publication or the first tick.
    AlreadyStarted,
    /// This process exhausted unique runtime access-token generations.
    RuntimeExhausted,
    /// No committed tick exists for a one-tick delta.
    NoCommittedTick,
    /// The replay capture belongs to another runtime instance.
    WrongCapture,
}

impl std::fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::World(error) => write!(
                f,
                "A component or identity operation failed without changing committed state: {error}"
            ),
            Self::Schedule(error) => write!(
                f,
                "System declarations could not form a valid schedule: {error}"
            ),
            Self::UndeclaredAccess => {
                f.write_str("A query or edit was requested without declared component access")
            }
            Self::AlreadyStarted => {
                f.write_str("Initial seeding was attempted after publication or the first tick")
            }
            Self::RuntimeExhausted => {
                f.write_str("This process exhausted unique runtime access-token generations")
            }
            Self::NoCommittedTick => f.write_str("No committed tick exists for a one-tick delta"),
            Self::WrongCapture => {
                f.write_str("The replay capture belongs to another runtime instance")
            }
        }
    }
}

impl Error for RuntimeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::World(error) => Some(error),
            Self::Schedule(error) => Some(error),
            _ => None,
        }
    }
}

impl From<RegisteredWorldError> for RuntimeError {
    fn from(error: RegisteredWorldError) -> Self {
        Self::World(error)
    }
}

pub(super) struct QueryExclusions {
    words: Vec<u64>,
    slots: Vec<u32>,
}

impl QueryExclusions {
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            words: vec![0; capacity.div_ceil(64)],
            slots: Vec::with_capacity(capacity),
        }
    }

    fn mark(&mut self, slot: usize) {
        let word = &mut self.words[slot / 64];
        let bit = 1_u64 << (slot % 64);
        if *word & bit == 0 {
            *word |= bit;
            self.slots
                .push(u32::try_from(slot).expect("validated slot address"));
        }
    }

    pub(super) fn clear(&mut self) {
        for slot in self.slots.drain(..) {
            self.words[slot as usize / 64] &= !(1_u64 << (slot % 64));
        }
    }
}



