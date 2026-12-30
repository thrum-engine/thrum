//! Identity and structural journal for one complete published endpoint.

use crate::{Handle, WorldEpoch};

/// Identity of one complete committed endpoint.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SnapshotId {
    /// Constructed world generation.
    pub epoch: WorldEpoch,
    /// Committed fixed tick.
    pub tick: u64,
}

/// The publication branch within one runtime. An edit or rewind advances
/// this identity even when the numeric tick stays the same or moves back.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct TimelineId(u64);

impl TimelineId {
    pub(super) const FIRST: Self = Self(0);

    pub(super) fn successor(self) -> Option<Self> {
        self.0.checked_add(1).map(Self)
    }

    pub(super) fn number(self) -> u64 {
        self.0
    }
}

/// Structural events retain order even when a despawn and spawn reuse a slot.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum StructuralChange {
    /// Retired checked handle.
    Despawn(Handle),
    /// Newly live checked handle.
    Spawn(Handle),
}

#[cfg(test)]
mod tests {
    use super::TimelineId;

    impl TimelineId {
        pub(in crate::sim) fn for_test(number: u64) -> Self {
            Self(number)
        }
    }

    #[test]
    fn no_rewind_or_edit_can_wrap_back_to_the_first_branch() {
        assert_eq!(TimelineId::FIRST.number(), 0);
        assert_eq!(
            TimelineId(u64::MAX - 1).successor(),
            Some(TimelineId(u64::MAX))
        );
        assert_eq!(TimelineId(u64::MAX).successor(), None);
    }
}
