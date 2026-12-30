//! The local draft follows the order of acknowledgments from the host.
use crate::{Resource, data::value::ValueRef, input::frame::session::Sample};
use std::sync::Arc;

/// The screen edits the latest local choice. The replicated resource trails
/// that choice until the ordered setup returns on this player's frame.
#[derive(Clone, Default)]
pub(super) struct Draft {
    choice: Choice,
    outstanding: usize,
}

#[derive(Clone, Default)]
enum Choice {
    #[default]
    Committed,
    Pending {
        value: ValueRef,
        order: Arc<Sample>,
    },
    Sent(ValueRef),
    TooLarge(ValueRef),
}

impl Draft {
    pub(super) fn value(&self) -> Option<&ValueRef> {
        match &self.choice {
            Choice::Committed => None,
            Choice::Sent(value) | Choice::TooLarge(value) | Choice::Pending { value, .. } => {
                Some(value)
            }
        }
    }

    pub(super) fn offer<T: Resource>(&mut self, value: T) -> bool {
        let value: ValueRef = Arc::new(value);
        self.choice = match Sample::lobby_setup(&value) {
            Some(order) => Choice::Pending {
                value,
                order: Arc::new(order),
            },
            None => Choice::TooLarge(value),
        };
        !self.blocked()
    }

    pub(super) fn blocked(&self) -> bool {
        matches!(self.choice, Choice::TooLarge(_))
    }

    pub(super) fn send(&mut self) -> Option<Sample> {
        let Choice::Pending { value, order } = &self.choice else {
            return None;
        };
        let order = order.as_ref().clone();
        self.choice = Choice::Sent(Arc::clone(value));
        self.outstanding += 1;
        Some(order)
    }

    pub(super) fn confirm(&mut self, count: usize) {
        // Confirm by order, not value. The host can choose A, B and A again.
        self.outstanding = self.outstanding.saturating_sub(count);
        if self.outstanding == 0 && matches!(self.choice, Choice::Sent(_)) {
            self.choice = Choice::Committed;
        }
    }

    pub(super) fn take_solo(&mut self) -> Option<ValueRef> {
        let value = self.value().cloned()?;
        *self = Self::default();
        Some(value)
    }
}
