//! One complete value per view. A feature publishes the next picture or
//! clears it. Drawers can copy it without keeping the lock as they encode.
use std::sync::{Arc, Mutex, PoisonError};

#[derive(Clone)]
pub(crate) struct Publisher<T: Copy> {
    reader: Reader<T>,
}

#[derive(Clone)]
pub(crate) struct Reader<T: Copy>(Arc<Mutex<Option<T>>>);

impl<T: Copy> Default for Publisher<T> {
    fn default() -> Self {
        Self {
            reader: Reader(Arc::default()),
        }
    }
}

impl<T: Copy> Publisher<T> {
    pub(crate) fn reader(&self) -> Reader<T> {
        self.reader.clone()
    }

    pub(crate) fn publish(&self, value: Option<T>) {
        *self.reader.0.lock().unwrap_or_else(PoisonError::into_inner) = value;
    }

    pub(crate) fn current(&self) -> Option<T> {
        self.reader.current()
    }
}

impl<T: Copy> Reader<T> {
    pub(crate) fn current(&self) -> Option<T> {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

#[cfg(test)]
mod tests {
    use super::Publisher;

    #[test]
    fn each_view_keeps_its_last_complete_sample_until_replaced_or_cleared() {
        let left = Publisher::default();
        let right = Publisher::default();
        let a = left.reader();
        let b = right.reader();
        assert_eq!(a.current(), None);
        left.publish(Some([1, 2]));
        right.publish(Some([3, 4]));
        let first = a.current();
        left.publish(Some([5, 6]));
        assert_eq!(a.current(), Some([5, 6]));
        left.publish(None);
        assert_eq!(first, Some([1, 2]));
        assert_eq!(a.current(), None);
        assert_eq!(b.current(), Some([3, 4]));
    }
}
