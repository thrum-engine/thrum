//! Bind the SDK's raw column and row views only through a checked world transaction.

use std::{any::TypeId, ptr::NonNull};

use crate::sim::rule_storage::{RuleRows, RuleStorage};
use crate::{
    Handle,
    sim::{
        RegisteredWorldError,
        access::WritePermit,
        runtime::{ReadPermit, WorldTxn},
    },
};

impl WorldTxn<'_> {
    /// Prepare the logical-to-physical row mapping for scoped rule lookups.
    pub fn rule_rows(&self) -> RuleRows {
        RuleRows {
            rows_by_slot: self
                .world
                .directory()
                .map(|directory| NonNull::from(directory.rows_by_slot()).cast()),
            len: self.world.capacity(),
        }
    }

    /// Prepare a raw column address under a checked permit. Rule callbacks use
    /// read permits to bind projections and independently require a write
    /// permit for each exclusive projection.
    ///
    /// # Errors
    ///
    /// The permit belongs to another runtime or callback.
    pub fn rule_storage<T: Send + Sync + 'static>(
        &mut self,
        permit: &ReadPermit<T>,
    ) -> Result<RuleStorage, RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if permit.system != self.system {
            return Err(RegisteredWorldError::WrongSystem);
        }
        let (values, presence, len) = self.world.rule_column_addresses::<T>(permit.component);
        Ok(RuleStorage {
            values,
            presence: Some(presence),
            len,
            type_id: TypeId::of::<T>(),
        })
    }

    /// Journal the preimages from one column after a scoped callback.
    ///
    /// # Errors
    ///
    /// The permit belongs to another runtime or callback.
    ///
    /// # Safety
    ///
    /// Each row must be a current, present handle of this callback, with its
    /// true preimage from before the loan. No column loans may still be in use.
    #[expect(
        unsafe_code,
        reason = "preimages must belong to this callback's scoped loans"
    )]
    pub unsafe fn journal_rule_column<T: PartialEq + Send + Sync + 'static>(
        &mut self,
        permit: &WritePermit<T>,
        preimages: impl IntoIterator<Item = (Handle, T)>,
        finite: impl Fn(&T) -> bool,
    ) -> Result<(), RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if permit.system != self.system {
            return Err(RegisteredWorldError::WrongSystem);
        }
        self.world
            .journal_rule_column(permit.component, preimages, self.undo, self.dirty, finite)
    }
    /// Apply a column’s queued values after a scoped callback.
    ///
    /// # Errors
    ///
    /// The permit belongs to another runtime or callback.
    ///
    /// # Safety
    ///
    /// Each row must be a current, present handle of this callback, owned by this projection. No column loans may still be in use.
    #[expect(
        unsafe_code,
        reason = "writes must belong to this callback's scoped projection"
    )]
    pub unsafe fn apply_rule_column<T: PartialEq + Send + Sync + 'static>(
        &mut self,
        permit: &WritePermit<T>,
        writes: impl IntoIterator<Item = (Handle, T)>,
        finite: impl Fn(&T) -> bool,
    ) -> Result<(), RegisteredWorldError> {
        if permit.nonce != self.nonce {
            return Err(RegisteredWorldError::WrongRuntime);
        }
        if permit.system != self.system {
            return Err(RegisteredWorldError::WrongSystem);
        }
        self.world
            .apply_rule_column(permit.component, writes, self.undo, self.dirty, finite)
    }
}
