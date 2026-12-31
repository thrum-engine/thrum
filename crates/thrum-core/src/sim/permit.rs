//! Tokens issued by a compiled system and checked when a transaction applies its edits.

use std::marker::PhantomData;

use crate::sim::schedule::SystemId;

/// Compile-checked permission to edit one registered component.
pub struct WritePermit<T: Send + Sync + 'static> {
    pub(in crate::sim) marker: PhantomData<T>,
    pub(in crate::sim) nonce: u64,
    pub(in crate::sim) system: SystemId,
    pub(in crate::sim) component: usize,
}

/// Compile-checked permission to spawn or despawn under one external resource.
pub struct StructuralPermit {
    pub(in crate::sim) resource: u64,
    pub(in crate::sim) nonce: u64,
    pub(in crate::sim) system: SystemId,
}

impl StructuralPermit {
    /// Owner-defined structural resource identity used at schedule closure.
    pub fn resource(&self) -> u64 {
        self.resource
    }
}
