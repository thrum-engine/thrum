//! One Metal counter sample buffer per live timed frame slot, on one device.
//! The native allocation trial still covers consumers outside this device context.

use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};

const METAL_SETS: usize = 32;

/// Cloned contexts share a limit. Opening another device starts a new accounting lifetime.
#[derive(Clone, Debug, Default)]
pub(crate) struct QueryBudget(Arc<AtomicUsize>);

impl QueryBudget {
    /// Reserve a whole render world before allocating any of its slots.
    pub(crate) fn claim<const N: usize>(&self) -> Option<[QuerySlot; N]> {
        self.0
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                n.checked_add(N).filter(|next| *next <= METAL_SETS)
            })
            .ok()?;
        Some(std::array::from_fn(|_| QuerySlot(Arc::clone(&self.0))))
    }
}

/// A slot goes back only after its query set drops, including on partial construction.
pub(crate) struct QuerySlot(Arc<AtomicUsize>);

impl Drop for QuerySlot {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::QueryBudget;

    #[test]
    fn two_worlds_share_a_limit_and_drop_slots_independently() {
        let first = QueryBudget::default();
        let other = first.clone();
        let reserved = first.claim::<30>().unwrap();
        let [a, b] = other.claim::<2>().unwrap();
        assert!(first.claim::<1>().is_none());
        drop(a);
        assert!(first.claim::<2>().is_none());
        let final_slot = other.claim::<1>().unwrap();
        assert!(first.claim::<1>().is_none());
        assert!(QueryBudget::default().claim::<32>().is_some());
        drop((b, reserved, final_slot));
        assert!(first.claim::<32>().is_some());
    }
}
