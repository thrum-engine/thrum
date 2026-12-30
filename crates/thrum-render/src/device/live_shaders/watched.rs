//! Shader identity shared by recipes. Retaining it keeps the compiler but never the registry.

use crate::device::{creation::Compiler, preparation_inputs::PipelineInput};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, atomic::AtomicBool};

pub(super) fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A shader and the text it was made from.
pub(super) type Version = (Arc<str>, PipelineInput<wgpu::ShaderModule>);

/// One shader the program made, in its newest version.
pub(super) struct Module {
    pub(super) site: Compiler,
    pub(super) label: String,
    pub(super) built: Arc<str>,
    /// The files it was joined from, by their places in the host's source table.
    pub(super) files: Vec<usize>,
    pub(super) made: Mutex<Version>,
    /// A pipeline was made with it, so it is idle once none is left.
    pub(super) used: AtomicBool,
}

impl Module {
    pub(super) fn newest(&self) -> wgpu::ShaderModule {
        wgpu::ShaderModule::clone(&lock(&self.made).1)
    }

    pub(super) fn text(&self) -> Arc<str> {
        Arc::clone(&lock(&self.made).0)
    }
}
