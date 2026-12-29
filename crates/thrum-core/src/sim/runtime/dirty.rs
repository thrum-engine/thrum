//! The rows written in place since the last rule's edits became visible.

use crate::sim::{
    column_world::{ColumnWorld, TentativeDirty},
    snapshot_ring::WordIndex,
};

/// One component's written slots, a bit each, and which words of those bits are not zero, so
/// that a tick that writes a few rows reads a few words.
struct Written {
    words: Vec<u64>,
    touched: WordIndex,
}

pub(super) struct DirectDirty(Vec<Written>);

impl DirectDirty {
    pub(super) fn new(components: usize, capacity: usize) -> Self {
        let words = capacity.div_ceil(64);
        Self(
            (0..components)
                .map(|_| Written {
                    words: vec![0; words],
                    touched: WordIndex::new(words),
                })
                .collect(),
        )
    }

    pub(super) fn clear(&mut self) {
        for written in &mut self.0 {
            for word in written.touched.indices() {
                written.words[word] = 0;
            }
            written.touched.clear();
        }
    }

    pub(super) fn is_empty(&self) -> bool {
        self.0.iter().all(|written| written.touched.is_empty())
    }

    pub(super) fn mark_and_clear(&mut self, world: &mut ColumnWorld, tick: u64) {
        for (component, written) in self.0.iter_mut().enumerate() {
            written.touched.order();
            for word in written.touched.indices() {
                let mut bits = std::mem::take(&mut written.words[word]);
                while bits != 0 {
                    let slot = word * 64 + bits.trailing_zeros() as usize;
                    let slot = u32::try_from(slot).expect("validated slot index");
                    world.mark_changed(component, world.handle_at(slot), tick);
                    bits &= bits - 1;
                }
            }
            written.touched.clear();
        }
    }
}

impl TentativeDirty for DirectDirty {
    fn is_marked(&self, component: usize, slot: u32) -> bool {
        self.0[component].words[slot as usize / 64] & (1_u64 << (slot % 64)) != 0
    }

    fn mark_first(&mut self, component: usize, slot: u32) -> bool {
        let written = &mut self.0[component];
        let index = slot as usize / 64;
        let word = &mut written.words[index];
        let bit = 1_u64 << (slot % 64);
        if *word & bit != 0 {
            return false;
        }
        if *word == 0 {
            written.touched.mark(index);
        }
        *word |= bit;
        true
    }
}
