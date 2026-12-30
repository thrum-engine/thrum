//! Keep descriptor identities alive only while their owners can lend the original handles.

use std::{ops::Deref, sync::Arc};

mod keys;
#[cfg(native_pinned_metal)]
pub(crate) use keys::InputKeys;
use keys::KeyedInput;
pub(super) use keys::{Descriptor, Descriptors, Layout};

/// A shader or layout created by a device site. Clones share its optional
/// descriptor metadata. Borrow it as a wgpu handle when building descriptors.
#[derive(Clone, Debug)]
pub struct PipelineInput<T>(Input<T>);

#[derive(Clone, Debug)]
enum Input<T> {
    Raw(T),
    Keyed(Arc<KeyedInput<T>>),
}

impl<T> PipelineInput<T> {
    #[inline]
    pub(crate) fn raw(handle: T) -> Self {
        Self(Input::Raw(handle))
    }

    #[cfg(native_pinned_metal)]
    pub(crate) fn keyed(handle: T, keys: &InputKeys, key: blake3::Hash) -> Self {
        Self(Input::Keyed(keys.track(handle, key)))
    }
}

impl<T> PipelineInput<T> {
    pub(super) fn described(self, descriptors: &Descriptors, data: Descriptor) -> Self {
        let mut input = match self.0 {
            Input::Keyed(input) => input,
            Input::Raw(handle) => Arc::new(KeyedInput::new(handle)),
        };
        // Sharing before the descriptor arrives loses the opportunity for reuse.
        if let Some(unique) = Arc::get_mut(&mut input) {
            descriptors.track(unique, data);
        }
        Self(Input::Keyed(input))
    }
}

impl<T: Clone> PipelineInput<T> {
    /// Use the handle outside pipeline preparation, without its descriptor metadata.
    #[inline]
    #[must_use]
    pub fn into_raw(self) -> T {
        match self.0 {
            Input::Raw(handle) => handle,
            Input::Keyed(input) => input.handle.clone(),
        }
    }
}

impl<T> Deref for PipelineInput<T> {
    type Target = T;

    #[inline]
    fn deref(&self) -> &T {
        match &self.0 {
            Input::Raw(handle) => handle,
            Input::Keyed(input) => &input.handle,
        }
    }
}
