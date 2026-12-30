//! Permit handles are tied to the runtime which issued them.
use crate::{definition::column::Bindings, execution::program::Program};
use thrum_core::sim::{GameRuntime, StructuralPermit, SystemId, TickGame};

pub(crate) const STRUCTURE: u64 = 1;

/// A permit is good for exactly one runtime. Replacing a world rebinds
/// these handles without editing the shared program or any other world.
pub(crate) struct WorldBindings(Vec<BoundSlot>);

pub(super) struct BoundSlot {
    pub(super) bindings: Bindings,
    pub(super) permit: Option<StructuralPermit>,
}

impl WorldBindings {
    pub(super) fn slot(&self, index: usize) -> &BoundSlot {
        &self.0[index]
    }
}
impl Program {
    pub(crate) fn bind<G: TickGame>(&self, runtime: &GameRuntime<G>) -> WorldBindings {
        WorldBindings(
            (0_u32..)
                .zip(self.slots())
                .map(|(index, slot)| {
                    let id = SystemId(index);
                    BoundSlot {
                        bindings: Bindings::new(runtime.permits(id), &slot.columns),
                        permit: runtime.structural_permit(id, STRUCTURE).ok(),
                    }
                })
                .collect(),
        )
    }
}
