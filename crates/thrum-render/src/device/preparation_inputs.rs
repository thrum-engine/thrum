//! Keep the inputs to a Metal stage key alive only as long as their creation handles.

use std::ops::Deref;

#[cfg(native_pinned_metal)]
mod keys;
#[cfg(native_pinned_metal)]
pub(crate) use keys::InputKeys;
#[cfg(native_pinned_metal)]
use keys::KeyedInput;
#[cfg(native_pinned_metal)]
use std::sync::Arc;

/// A shader or layout created by a device site. Clones share its optional Metal
/// stage-key metadata. Borrow it as a wgpu handle when building descriptors.
#[derive(Clone, Debug)]
pub struct PipelineInput<T>(Input<T>);

#[derive(Clone, Debug)]
enum Input<T> {
    Raw(T),
    #[cfg(native_pinned_metal)]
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

impl<T: Clone> PipelineInput<T> {
    /// Use the handle outside pipeline preparation, without its stage-key metadata.
    #[inline]
    #[must_use]
    pub fn into_raw(self) -> T {
        match self.0 {
            Input::Raw(handle) => handle,
            #[cfg(native_pinned_metal)]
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
            #[cfg(native_pinned_metal)]
            Input::Keyed(input) => &input.handle,
        }
    }
}
