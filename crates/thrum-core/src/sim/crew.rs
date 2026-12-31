//! Hands for the work of one tick.
//!
//! The thread that has the work shares it out and takes shares itself, and helpers take what is left.
//! It never waits for a helper to come, only for one that has begun a share, so a computer that is
//! busy elsewhere costs a tick little more than working alone. Who does which share, and when, is
//! chance. So a share writes only what is its own, and whoever asked puts the results together in an
//! order that the world gives. [`Executor::shuffled`] is there for a test of that.
//!
//! [`Executor::shuffled`]: super::executor::Executor::shuffled

use std::{cell::Cell, marker::PhantomData, ptr::NonNull, slice};

use crate::profile::philox2x32_10;

#[cfg(not(target_arch = "wasm32"))]
mod pool;

/// A world borrows its allotted hands for one call. A nested call on the same
/// hands works alone. A game beside it can claim its own hands independently.
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::sim) fn gather<R>(first: usize, helpers: usize, work: impl FnOnce(&Crew) -> R) -> R {
    let hands = pool::Reservation::claim(first, helpers).map_or(Hands::Alone, Hands::Pool);
    work(&Crew(hands))
}

#[cfg(test)]
pub(in crate::sim) mod tests;

/// Whoever is at hand for the work of a tick, from [`Executor::with_crew`](super::executor::Executor::with_crew).
/// It belongs to the thread that asked for it.
pub struct Crew(Hands);

enum Hands {
    /// Only the thread that asks. It takes the shares in their order.
    Alone,
    /// Only that thread, in an order drawn anew each time. Holds the seed and how often it drew.
    Shuffled(u32, Cell<u64>),
    #[cfg(not(target_arch = "wasm32"))]
    Pool(pool::Reservation),
}

impl Crew {
    pub(super) fn alone() -> Self {
        Self(Hands::Alone)
    }

    pub(super) fn shuffled(seed: u32) -> Self {
        Self(Hands::Shuffled(seed, Cell::new(0)))
    }

    /// Whether shares run in order on the caller. A shuffled crew still
    /// exercises the parallel path even on a single-threaded target.
    #[must_use]
    pub fn is_serial(&self) -> bool {
        matches!(self.0, Hands::Alone)
    }

    /// How many there may be.
    #[must_use]
    pub fn hands(&self) -> usize {
        match self.0 {
            #[cfg(not(target_arch = "wasm32"))]
            Hands::Pool(ref reservation) => reservation.hands(),
            _ => 1,
        }
    }

    /// Run each share once, by its number from zero, and return when all are done.
    ///
    /// # Panics
    /// A share did, once the others are done.
    pub fn share(&self, shares: usize, run: impl Fn(usize) + Sync) {
        match &self.0 {
            #[cfg(not(target_arch = "wasm32"))]
            Hands::Pool(reservation) if shares > 1 => {
                reservation.share(shares, &run);
            }
            Hands::Shuffled(seed, drawn) => {
                let mut order: Vec<_> = (0..shares).collect();
                for left in (1..shares).rev() {
                    drawn.set(drawn.get() + 1);
                    let draw = philox2x32_10(drawn.get(), *seed) % (left as u64 + 1);
                    order.swap(left, usize::try_from(draw).expect("no more than there are"));
                }
                order.into_iter().for_each(run);
            }
            _ => (0..shares).for_each(run),
        }
    }

    /// Share out items, `most` to a share. Each share is given the place of its first.
    pub fn each_mut<T: Send>(
        &self,
        items: &mut [T],
        most: usize,
        run: impl Fn(usize, &mut [T]) + Sync,
    ) {
        let count = items.len();
        let items = Apart::new(items);
        self.share(count.div_ceil(most), |share| {
            let from = share * most;
            // SAFETY: a share is run once, and no other has an item of this part.
            #[expect(unsafe_code, reason = "lend each share its own part of a slice")]
            let own = unsafe { items.part(from, most.min(count - from)) };
            run(from, own);
        });
    }
}

/// Disjoint ranges borrowed for the duration of one call to the crew.
struct Apart<'a, T> {
    first: NonNull<T>,
    count: usize,
    lent: PhantomData<&'a mut [T]>,
}

// SAFETY: only Crew::each_mut lends a part, exactly once per non-overlapping range.
#[expect(unsafe_code, reason = "let several threads have items of one slice")]
unsafe impl<T: Send> Sync for Apart<'_, T> {}

impl<'a, T> Apart<'a, T> {
    /// Lend out these.
    fn new(items: &'a mut [T]) -> Self {
        Self {
            first: NonNull::from(&mut *items).cast(),
            count: items.len(),
            lent: PhantomData,
        }
    }

    fn at(&self, item: usize) -> *mut T {
        self.first.as_ptr().wrapping_add(item)
    }

    /// Change so many from one on.
    ///
    /// # Safety
    /// Nobody else reads or changes them while the answer is held.
    #[expect(unsafe_code, reason = "its caller knows what others change")]
    #[expect(
        clippy::mut_from_ref,
        reason = "the caller promises it is the only one"
    )]
    unsafe fn part(&self, from: usize, count: usize) -> &mut [T] {
        assert!(from + count <= self.count, "items of those lent");
        // SAFETY: they are lent items side by side, and the caller promises the rest.
        unsafe { slice::from_raw_parts_mut(self.at(from), count) }
    }
}
