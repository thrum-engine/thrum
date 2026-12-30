//! What a reader that keeps something worked out from the world asks to learn whether it still
//! holds, and which slots to work out again.

use super::{
    ColumnRead, GameRuntime, ReadPermit, RegisteredWorldError, TickGame, WorldRead, WorldTxn,
};
use std::{fmt, marker::PhantomData};

/// A moment in one component's record of written slots. Keep it beside the
/// result computed from that component. A new world requires a fresh read.
///
/// A different component's history can have exactly the same length.
///
/// ```compile_fail,E0308
/// use thrum_core::sim::{ChangePoint, ReadPermit, WorldRead};
/// struct Position;
/// struct Collider;
/// fn mixed(world: &WorldRead<'_>, positions: &ReadPermit<Position>, seen: ChangePoint<Collider>) {
///     let _ = world.changed_since(positions, Some(seen));
/// }
/// ```
pub struct ChangePoint<T> {
    nonce: u64,
    at: u64,
    column: PhantomData<fn(T) -> T>,
}

// These traits describe the reader's position. No component is copied or compared.
impl<T> Copy for ChangePoint<T> {}
impl<T> Clone for ChangePoint<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> PartialEq for ChangePoint<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.nonce, self.at) == (other.nonce, other.at)
    }
}
impl<T> Eq for ChangePoint<T> {}
impl<T> fmt::Debug for ChangePoint<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangePoint")
            .field("nonce", &self.nonce)
            .field("at", &self.at)
            .finish()
    }
}

/// The slots written since a [`ChangePoint`] for the same component.
pub struct ChangedSlots<'a, T> {
    /// The moment to ask from next time.
    pub now: ChangePoint<T>,
    /// Slots in write order, including repeated writes and membership changes.
    /// `None` requires a full refresh because the record cannot answer this read.
    pub slots: Option<&'a [u32]>,
}

impl<T> Copy for ChangedSlots<'_, T> {}
impl<T> Clone for ChangedSlots<'_, T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> fmt::Debug for ChangedSlots<'_, T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ChangedSlots")
            .field("now", &self.now)
            .field("slots", &self.slots)
            .finish()
    }
}

impl<G: TickGame> GameRuntime<G> {
    /// How many slots the world, and whoever told it with [`WorldRead::look_at`], has looked at
    /// one by one so far. It says what a tick costs where a time would say how busy the machine
    /// is.
    pub fn looked(&self) -> u64 {
        self.world.looked()
    }
}

impl WorldRead<'_> {
    /// Which running world this is, so that a reader keeps nothing from another one.
    pub fn instance(&self) -> u64 {
        self.nonce
    }

    /// How many slots, from the first, ever held an entity. Every live entity is in one of them.
    pub fn used_slots(&self) -> usize {
        self.world.ever_used_slots()
    }

    /// Visit live entities in ascending slot order, even when a dense directory
    /// has moved their component rows. The allocation history stays private.
    ///
    /// # Panics
    /// The world's private slot addresses must fit a validated handle.
    pub fn live_slots(&self) -> impl Iterator<Item = super::LiveSlot<'_>> + '_ {
        self.world.occupied().filter_map(|index| {
            self.live_at_slot(u32::try_from(index).expect("validated capacity"))
        })
    }

    /// A number that moves on whenever an entity comes or goes, and never goes back.
    pub fn lives(&self) -> u64 {
        self.world.lives()
    }

    /// Say that this many slots were looked at one by one, for [`GameRuntime::looked`].
    pub fn look_at(&self, slots: usize) {
        self.world.look_at(slots);
    }

    /// The slots of one component written after a moment, or all of them for a reader that has
    /// not looked yet. The component must be [followed](crate::sim::ComponentRegistry::follow):
    /// of any other the answer is always that any slot may have changed.
    ///
    /// # Errors
    ///
    /// The permit belongs to another runtime or callback.
    pub fn changed_since<T: Send + Sync + 'static>(
        &self,
        permit: &ReadPermit<T>,
        moment: Option<ChangePoint<T>>,
    ) -> Result<ChangedSlots<'_, T>, RegisteredWorldError> {
        self.check(permit)?;
        let now = ChangePoint {
            column: PhantomData,
            nonce: self.nonce,
            at: self.world.written(permit.component),
        };
        let slots = moment
            .filter(|moment| moment.nonce == self.nonce)
            .and_then(|moment| self.world.written_since(permit.component, moment.at));
        Ok(ChangedSlots { now, slots })
    }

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
}

impl WorldTxn<'_> {
    /// As [`WorldRead::look_at`], for what a system finds that it looked at when it ends.
    pub fn look_at(&self, slots: usize) {
        self.world.look_at(slots);
    }
}

impl<T: Send + Sync + 'static> ColumnRead<'_, T> {
    /// A number that moves on whenever an entity gains or loses this component, or its row
    /// moves, and never goes back.
    pub fn members(&self) -> u64 {
        (self.world.installs() << 40) + self.column.members()
    }

    /// How many entities have this component.
    pub fn held(&self) -> usize {
        self.column.held()
    }

    /// The slots of the entities that have this component, in the order their rows are stored.
    ///
    /// # Panics
    /// Never: a world's slots have u32 addresses.
    pub fn slots(&self) -> impl Iterator<Item = u32> + '_ {
        self.column
            .rows_present()
            .map(|row| u32::try_from(self.world.slot_at_row(row)).expect("validated slot capacity"))
    }
}
