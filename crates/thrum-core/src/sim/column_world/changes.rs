//! What a world remembers about its own changes, so that whoever keeps something worked out
//! from it pays for what changed and not for the world.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use crate::profile::{
    StateBytes,
    runs::{Countdown, Repeated},
};

use super::slot::Slot;

/// One component's written slots, for the readers that follow it.
#[derive(Default)]
pub(super) struct Trail {
    followed: bool,
    /// How many writes came before the first one kept.
    start: u64,
    /// Mirror the wrapped prefix to keep every reader's window contiguous.
    /// No copy is needed until a writer actually wraps.
    slots: Vec<u32>,
    oldest: usize,
    /// A reader that has not looked for this many writes looks at everything.
    most: usize,
    /// Moves on with every write to the component's values, membership or change ticks, whether
    /// or not anybody follows it.
    revision: u64,
}

impl Trail {
    pub(super) fn new(followed: bool, capacity: usize) -> Self {
        Self {
            followed,
            most: capacity.saturating_mul(4).max(1_024),
            ..Self::default()
        }
    }

    pub(super) fn wrote(&mut self, slot: u32) {
        self.revision += 1;
        if !self.followed {
            return;
        }
        if self.slots.len() < self.most {
            self.slots.push(slot);
            return;
        }
        self.slots[self.oldest] = slot;
        let copy = self.most + self.oldest;
        if copy < self.slots.len() {
            self.slots[copy] = slot;
        } else {
            self.slots.push(slot);
        }
        self.oldest += 1;
        if self.oldest == self.most {
            self.oldest = 0;
        }
        self.start += 1;
    }

    /// Any slot may have changed.
    pub(super) fn forget(&mut self) {
        self.revision += 1;
        self.start = self.now() + 1;
        self.oldest = 0;
        self.slots.clear();
    }

    pub(super) fn revised(&mut self) {
        self.revision += 1;
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    pub(super) fn now(&self) -> u64 {
        self.start + self.slots.len().min(self.most) as u64
    }

    pub(super) fn since(&self, at: u64) -> Option<&[u32]> {
        if !self.followed {
            return None;
        }
        let first = usize::try_from(at.checked_sub(self.start)?).ok()?;
        let last = self.oldest + self.slots.len().min(self.most);
        self.slots[self.oldest..last].get(first..)
    }
}

/// How often each column's part of the digest is worked out again, and the parts of it that are
/// the same in every digest of a world.
pub(super) struct DigestParts {
    /// By component: the revision a column was digested at, and what that gave.
    pub(super) columns: Mutex<Vec<Option<(u64, u64)>>>,
    /// How many digests were taken.
    digests: AtomicU64,
    /// The metadata of a slot that no entity ever had.
    pub(super) unused_slot: Repeated,
    /// The free list of a world that never had an entity.
    pub(super) unused_free: Countdown,
}

impl DigestParts {
    pub(super) fn new(capacity: usize, components: usize) -> Self {
        let mut unused = StateBytes::new(64);
        unused.record(|digest| Slot::UNUSED.encode(digest));
        Self {
            columns: Mutex::new(vec![None; components]),
            digests: AtomicU64::new(0),
            unused_slot: Repeated::new(&unused.into_bytes().expect("a slot is small"), capacity),
            unused_free: Countdown::new(capacity),
        }
    }

    /// A build with debug assertions checks what every 64th digest takes for granted. Checking each
    /// would cost a game in development what it holds and has room for in every tick.
    pub(super) fn check_this_one(&self) -> bool {
        cfg!(debug_assertions) && self.digests.fetch_add(1, Ordering::Relaxed) % 64 == 63
    }
}

#[cfg(test)]
mod tests {
    use super::Trail;

    #[test]
    fn fast_and_slow_readers_keep_their_own_change_points_across_wraps() {
        let mut trail = Trail::new(true, 8);
        let mut history = Vec::new();
        let initial = trail.now();
        for index in 0..(trail.most * 3 + 5) {
            let recent = trail.now();
            let slot = u32::try_from(index % 7).expect("slot");
            trail.wrote(slot);
            history.push(slot);
            assert_eq!(trail.since(recent), Some(&[slot][..]));
            let start = history.len().saturating_sub(trail.most);
            let first = initial + start as u64;
            assert_eq!(trail.since(first), Some(&history[start..]));
            if start != 0 {
                assert_eq!(trail.since(first - 1), None);
            }
            assert_eq!(trail.since(trail.now()), Some(&[][..]));
            assert_eq!(trail.since(trail.now() + 1), None);
        }
        let old = trail.now();
        trail.forget();
        assert_eq!(trail.since(old), None);
        let after = trail.now();
        trail.wrote(2);
        trail.wrote(2);
        assert_eq!(trail.since(after), Some(&[2, 2][..]));
        let mut absent = Trail::new(false, 8);
        absent.wrote(3);
        assert!(absent.since(0).is_none());
        assert_eq!(absent.slots.capacity(), 0);
    }
}
