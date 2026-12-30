//! Charge a row at a time, whether a flood is polled to completion or suspended.
use crate::interaction::grid::SIDE;
use std::{future::poll_fn, task::Poll};
/// One row of work or a batch of the same size in the flood stack.
/// A full chart resample without a shore sponge charges four per row.
/// Count even a partial final batch in full. Rows of a sweep keep their
/// original summation and connection order across slice boundaries.
pub(super) struct Budget {
    spent: usize,
    quantum: usize,
}

impl Budget {
    pub(super) fn new(quantum: usize) -> Self {
        Self { spent: 0, quantum }
    }

    pub(super) fn spent(&self) -> usize {
        self.spent
    }

    pub(super) async fn row(&mut self) {
        if self.spent > 0 && self.spent.is_multiple_of(self.quantum) {
            let mut resume = false;
            poll_fn(|_| {
                if std::mem::replace(&mut resume, true) {
                    Poll::Ready(())
                } else {
                    Poll::Pending
                }
            })
            .await;
        }
        self.spent += SIDE;
    }
}
