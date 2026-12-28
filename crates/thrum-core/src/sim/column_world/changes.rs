//! What a world remembers about its own changes, so that whoever keeps something worked out
//! from it pays for what changed and not for the world.

use std::sync::{
    Mutex,
    atomic::{AtomicU64, Ordering},
};

use crate::profile::{Countdown, Repeated, StateBytes};

use super::{ColumnWorld, Slot};

/// A moment in one component's record of written slots. Keep it beside what was worked out from
/// the component, and ask [`WorldRead::changed_since`](crate::sim::WorldRead::changed_since)
/// for the slots written after it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct ChangePoint {
    pub(in crate::sim) nonce: u64,
    pub(in crate::sim) at: u64,
}

/// The slots written since a [`ChangePoint`].
#[derive(Clone, Copy, Debug)]
pub struct ChangedSlots<'a> {
    /// The moment to ask from next time.
    pub now: ChangePoint,
    /// Each written slot, in the order of the writes and as often as it was written. A slot whose
    /// entity came or went is among them. `None` when any slot may have changed, because the
    /// record does not reach back so far.
    pub slots: Option<&'a [u32]>,
}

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

/// How many slots a world has looked at one by one, for the tests that hold it to what changed.
#[derive(Default)]
pub(super) struct Looked(AtomicU64);

impl Looked {
    pub(super) fn at(&self, slots: usize) {
        self.0.fetch_add(slots as u64, Ordering::Relaxed);
    }

    pub(super) fn count(&self) -> u64 {
        self.0.load(Ordering::Relaxed)
    }
}

impl ColumnWorld {
    /// No slot past the used ones was ever touched, and the free list ends with them in order.
    pub(super) fn check_unused(&self) {
        let unused = &self.slots[self.ever_used_slots..];
        assert!(unused.iter().all(|slot| *slot == Slot::UNUSED));
        let numbers = self.free[..unused.len()].iter();
        let expected = (0..self.slots.len()).rev();
        assert!(
            numbers
                .zip(expected)
                .all(|(&slot, expected)| slot as usize == expected)
        );
    }

    /// A kept part differs when something wrote to a column and did not say so.
    pub(super) fn check_kept(&self, component: usize, kept: u64) {
        let schema = self.registry.entries[component].schema;
        assert_eq!(
            self.digest_column(component),
            Ok(kept),
            "{schema:?} was written past its Trail, so its digest and Space2d are stale"
        );
    }

    /// The slots that ever held an entity. No slot from here on does: each is as the world was
    /// made with it, and they are the last ones the free list gives out, from the lowest up.
    pub(in crate::sim) fn ever_used_slots(&self) -> usize {
        self.ever_used_slots
    }

    pub(in crate::sim) fn occupied(&self) -> impl Iterator<Item = usize> + '_ {
        self.live_slots.slots()
    }

    /// Work out how many slots are in use after the whole world was replaced.
    pub(super) fn measure_used(&mut self) {
        let capacity = self.slots.len();
        let touched = self
            .slots
            .iter()
            .rposition(|slot| *slot != Slot::UNUSED)
            .map_or(0, |last| last + 1);
        let ticked = self
            .change_ticks
            .chunks(capacity.max(1))
            .filter_map(|ticks| ticks.iter().rposition(|&tick| tick != 0))
            .max()
            .map_or(0, |last| last + 1);
        let in_order = self
            .free
            .iter()
            .zip((0..capacity).rev())
            .take_while(|&(&slot, expected)| slot as usize == expected)
            .count();
        self.ever_used_slots = touched.max(ticked).max(capacity - in_order);
        self.live_slots.clear();
        for (index, slot) in self.slots[..self.ever_used_slots].iter().enumerate() {
            if slot.stable.is_some() {
                self.live_slots.set(index, true);
            }
        }
    }

    /// Everything about the world may have changed.
    pub(super) fn forget_changes(&mut self) {
        self.lives += 1;
        for trail in &mut self.trails {
            trail.forget();
        }
    }

    pub(in crate::sim) fn lives(&self) -> u64 {
        self.lives
    }

    pub(in crate::sim) fn installs(&self) -> u64 {
        self.installs
    }

    pub(in crate::sim) fn looked(&self) -> u64 {
        self.looked.count()
    }

    /// Note slots that were looked at outside the world.
    pub(in crate::sim) fn look_at(&self, slots: usize) {
        self.looked.at(slots);
    }

    pub(in crate::sim) fn written_since(&self, component: usize, at: u64) -> Option<&[u32]> {
        self.trails[component].since(at)
    }

    pub(in crate::sim) fn written(&self, component: usize) -> u64 {
        self.trails[component].now()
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
