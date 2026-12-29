//! Reuse an allocation only when no reader can observe it. A sole strong
//! reference is insufficient because a weak observer can still upgrade.
use std::{collections::VecDeque, sync::Arc};

pub(super) fn unobserved<'a, T: ?Sized + 'a>(
    mut values: impl Iterator<Item = &'a mut Arc<T>>,
) -> Option<usize> {
    values.position(|value| Arc::get_mut(value).is_some())
}

/// Only the writer queues allocations it installed. Snapshots can borrow
/// the current value without acquiring a retirement queue.
pub(super) struct Pool<T: ?Sized> {
    values: VecDeque<Arc<T>>,
    owns_current: bool,
}

impl<T: ?Sized> Default for Pool<T> {
    fn default() -> Self {
        Self {
            values: VecDeque::new(),
            owns_current: false,
        }
    }
}

impl<T: ?Sized> Pool<T> {
    pub(super) fn retired(&mut self) -> Option<Arc<T>> {
        // A slow reader of the oldest page must not pin later pages.
        let index = unobserved(self.values.iter_mut())?;
        self.values.remove(index)
    }

    pub(super) fn release(&mut self, old: Arc<T>) {
        if std::mem::take(&mut self.owns_current) {
            self.values.push_back(old);
        }
    }

    pub(super) fn install(&mut self, current: &mut Arc<T>, fresh: Arc<T>) {
        self.release(std::mem::replace(current, fresh));
        self.owns_current = true;
    }
}

#[cfg(test)]
mod pool_tests {
    impl<T: ?Sized> super::Pool<T> {
        pub(in super::super) fn len(&self) -> usize {
            self.values.len()
        }
    }
}
