//! Metal keys follow their handles. A reader borrows the keys for one descriptor.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex, MutexGuard, PoisonError, Weak},
};

type Keys = Mutex<HashMap<usize, blake3::Hash>>;

#[derive(Debug, Default)]
pub(crate) struct InputKeys(Arc<Keys>);

#[derive(Debug)]
pub(super) struct KeyedInput<T> {
    pub(super) handle: T,
    keys: Weak<Keys>,
}

impl InputKeys {
    pub(crate) fn read(&self) -> InputReader<'_> {
        InputReader(self.lock())
    }

    fn lock(&self) -> MutexGuard<'_, HashMap<usize, blake3::Hash>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn track<T>(&self, handle: T, key: blake3::Hash) -> Arc<KeyedInput<T>> {
        let input = Arc::new(KeyedInput {
            handle,
            keys: Arc::downgrade(&self.0),
        });
        self.lock().insert(address(&input.handle), key);
        input
    }
}

impl<T> Drop for KeyedInput<T> {
    fn drop(&mut self) {
        if let Some(keys) = self.keys.upgrade() {
            keys.lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&address(&self.handle));
        }
    }
}

// Descriptors borrow the handle inside its stable Arc allocation. Its address
// identifies that exact borrow, including across devices and wgpu instances.
fn address<T>(handle: &T) -> usize {
    std::ptr::from_ref(handle).addr()
}

pub(crate) struct InputReader<'a>(MutexGuard<'a, HashMap<usize, blake3::Hash>>);

impl InputReader<'_> {
    pub(crate) fn get<T>(&self, handle: &T) -> Option<&blake3::Hash> {
        self.0.get(&address(handle))
    }
}
