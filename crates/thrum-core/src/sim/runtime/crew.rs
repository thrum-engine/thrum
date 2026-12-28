//! Hands for the work of one tick.
//!
//! The thread that has the work shares it out and takes shares itself, and helpers take what is left.
//! It never waits for a helper to come, only for one that has begun a share, so a computer that is
//! busy elsewhere costs a tick little more than working alone. Who does which share, and when, is
//! chance. So a share writes only what is its own, and whoever asked puts the results together in an
//! order that the world gives. [`Executor::shuffled`] is there for a test of that.
//!
//! [`Executor::shuffled`]: super::Executor::shuffled

use std::{cell::Cell, marker::PhantomData, ptr::NonNull, slice};

use crate::profile::philox2x32_10;

#[cfg(not(target_arch = "wasm32"))]
mod pool;
#[cfg(not(target_arch = "wasm32"))]
pub(in crate::sim) use pool::{each_row, gather, usual_helpers};

#[cfg(test)]
mod tests;

/// Whoever is at hand for the work of a tick, from [`Executor::with_crew`](super::Executor::with_crew).
/// It belongs to the thread that asked for it.
pub struct Crew(Hands);

enum Hands {
    /// Only the thread that asks. It takes the shares in their order.
    Alone,
    /// Only that thread, in an order drawn anew each time. Holds the seed and how often it drew.
    Shuffled(u32, Cell<u64>),
    #[cfg(not(target_arch = "wasm32"))]
    Pool(&'static pool::Pool, usize),
}

impl Crew {
    pub(super) fn alone() -> Self {
        Self(Hands::Alone)
    }

    pub(super) fn shuffled(seed: u32) -> Self {
        Self(Hands::Shuffled(seed, Cell::new(0)))
    }

    /// How many there may be.
    #[must_use]
    pub fn hands(&self) -> usize {
        match self.0 {
            #[cfg(not(target_arch = "wasm32"))]
            Hands::Pool(_, helpers) => helpers + 1,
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
            Hands::Pool(pool, helpers) if shares > 1 => pool.share(shares, *helpers, &run),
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

/// Items that the shares of some work change at once, each share its own.
///
/// It is for work where which items a share changes is known only from the world. Where a share has
/// a run of them, [`Crew::each_mut`] needs no promise.
pub struct Apart<'a, T> {
    first: NonNull<T>,
    count: usize,
    lent: PhantomData<&'a mut [T]>,
}

// SAFETY: whoever reaches an item through this promises that no other thread changes it meanwhile, so
// it is as if the item were sent to that thread, or lent to several who read it, for which `item` asks
// that it can be.
#[expect(unsafe_code, reason = "let several threads have items of one slice")]
unsafe impl<T: Send> Sync for Apart<'_, T> {}

impl<'a, T> Apart<'a, T> {
    /// Lend out these.
    pub fn new(items: &'a mut [T]) -> Self {
        Self {
            first: NonNull::from(&mut *items).cast(),
            count: items.len(),
            lent: PhantomData,
        }
    }

    fn at(&self, item: usize) -> *mut T {
        self.first.as_ptr().wrapping_add(item)
    }

    /// Read one.
    ///
    /// # Safety
    /// Nobody changes it while the answer is held.
    ///
    /// # Panics
    /// There is no such item.
    #[inline]
    #[expect(unsafe_code, reason = "its caller knows what others change")]
    pub unsafe fn item(&self, item: usize) -> &T
    where
        T: Sync,
    {
        assert!(item < self.count, "an item of those lent");
        // SAFETY: it is one of the lent items, and the caller promises the rest.
        unsafe { &*self.at(item) }
    }

    /// Change one.
    ///
    /// # Safety
    /// Nobody else reads or changes it while the answer is held.
    ///
    /// # Panics
    /// There is no such item.
    #[inline]
    #[expect(unsafe_code, reason = "its caller knows what others change")]
    #[expect(
        clippy::mut_from_ref,
        reason = "the caller promises it is the only one"
    )]
    pub unsafe fn item_mut(&self, item: usize) -> &mut T {
        assert!(item < self.count, "an item of those lent");
        // SAFETY: it is one of the lent items, and the caller promises the rest.
        unsafe { &mut *self.at(item) }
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
