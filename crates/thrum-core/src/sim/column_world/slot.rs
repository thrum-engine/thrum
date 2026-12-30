//! Logical slot identity and its canonical bytes, shared by live and restored worlds.

use crate::StableId;

#[derive(Clone, Copy, Eq, PartialEq)]
pub(super) struct Slot {
    pub(super) generation: u64,
    pub(super) stable: Option<StableId>,
    pub(super) structural_tick: u64,
}

impl Slot {
    /// A slot that no entity ever had.
    pub(super) const UNUSED: Self = Self {
        generation: 1,
        stable: None,
        structural_tick: 0,
    };

    pub(super) fn encode(&self, digest: &mut crate::profile::Digest<'_>) {
        use crate::profile::StateEncode;
        self.stable.is_some().encode(digest);
        self.generation.encode(digest);
        self.stable.map_or(0, |id| id.0).encode(digest);
        self.structural_tick.encode(digest);
    }
}
