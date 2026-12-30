//! Metal keys and explicit descriptors follow their original creation handles.

#[cfg(native_pinned_metal)]
use std::sync::MutexGuard;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, PoisonError, Weak},
};

#[cfg(native_pinned_metal)]
type Keys = Mutex<HashMap<usize, blake3::Hash>>;

#[cfg(native_pinned_metal)]
#[derive(Debug, Default)]
pub(crate) struct InputKeys(Arc<Keys>);

type Entries = Arc<[wgpu::BindGroupLayoutEntry]>;
type Catalog = Mutex<HashMap<usize, Descriptor>>;

pub(in crate::device) enum Descriptor {
    Bindings(Entries),
    Shader(Arc<str>),
    Pipeline(Arc<Layout>),
}

#[derive(Clone, Default)]
pub(in crate::device) struct Descriptors(Arc<Catalog>);

/// The complete layout, including unused group slots.
#[derive(PartialEq, Eq, Hash)]
pub(in crate::device) struct Layout {
    groups: Vec<Option<Entries>>,
    immediate_size: u32,
}

impl Descriptors {
    pub(super) fn track<T>(&self, input: &mut KeyedInput<T>, data: Descriptor) {
        input.descriptors = Arc::downgrade(&self.0);
        self.0
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(address(&input.handle), data);
    }

    pub(in crate::device) fn shader(&self, shader: &wgpu::ShaderModule) -> Option<Arc<str>> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match known.get(&address(shader))? {
            Descriptor::Shader(text) => Some(Arc::clone(text)),
            _ => None,
        }
    }

    pub(in crate::device) fn pipeline(&self, layout: &wgpu::PipelineLayout) -> Option<Arc<Layout>> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        match known.get(&address(layout))? {
            Descriptor::Pipeline(layout) => Some(Arc::clone(layout)),
            _ => None,
        }
    }

    pub(in crate::device) fn layout(
        &self,
        desc: &wgpu::PipelineLayoutDescriptor<'_>,
    ) -> Option<Layout> {
        let known = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let mut groups = Vec::with_capacity(desc.bind_group_layouts.len());
        for group in desc.bind_group_layouts {
            groups.push(match group {
                Some(handle) => {
                    let Descriptor::Bindings(entries) = known.get(&address(*handle))? else {
                        return None;
                    };
                    Some(Arc::clone(entries))
                }
                None => None,
            });
        }
        Some(Layout {
            groups,
            immediate_size: desc.immediate_size,
        })
    }
}

#[derive(Debug)]
pub(super) struct KeyedInput<T> {
    pub(super) handle: T,
    #[cfg(native_pinned_metal)]
    keys: Weak<Keys>,
    descriptors: Weak<Catalog>,
}

impl<T> KeyedInput<T> {
    pub(super) fn new(handle: T) -> Self {
        Self {
            handle,
            #[cfg(native_pinned_metal)]
            keys: Weak::new(),
            descriptors: Weak::new(),
        }
    }
}

#[cfg(native_pinned_metal)]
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
            descriptors: Weak::new(),
        });
        self.lock().insert(address(&input.handle), key);
        input
    }
}

impl<T> Drop for KeyedInput<T> {
    fn drop(&mut self) {
        if let Some(descriptors) = self.descriptors.upgrade() {
            descriptors
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .remove(&address(&self.handle));
        }
        #[cfg(native_pinned_metal)]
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

#[cfg(native_pinned_metal)]
pub(crate) struct InputReader<'a>(MutexGuard<'a, HashMap<usize, blake3::Hash>>);

#[cfg(native_pinned_metal)]
impl InputReader<'_> {
    pub(crate) fn get<T>(&self, handle: &T) -> Option<&blake3::Hash> {
        self.0.get(&address(handle))
    }
}
