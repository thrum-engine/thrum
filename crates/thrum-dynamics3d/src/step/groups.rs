//! Read-only activity for a wake wave and the common rule for joining two ranks.
use super::ranks::Ranks;

pub(super) struct Active<'a> {
    pub(super) ranks: &'a Ranks,
    pub(super) waves: &'a [u8],
    pub(super) asleep: &'a [bool],
}

impl Active<'_> {
    /// Whether a body that can be pushed moves in this tick.
    pub(super) fn has_work(&self, rank: usize) -> bool {
        self.ranks.dynamic().get(rank) == Some(&true) && self.waves[rank] != 0
    }
}

pub(super) fn root(parents: &mut [usize], mut rank: usize) -> usize {
    while parents[rank] != rank {
        let parent = parents[rank];
        parents[rank] = parents[parent];
        rank = parent;
    }
    rank
}

/// Join two islands. The lesser rank is the root, so islands do not depend on the order
/// of joins.
pub(super) fn join(parents: &mut [usize], a: usize, b: usize) {
    let (a, b) = (root(parents, a), root(parents, b));
    if a != b {
        parents[a.max(b)] = a.min(b);
    }
}
