//! Optional device constructors selected by the game's declarations.
//! A catalog can register a constructor without reaching a running host.

use super::assets::Assets;
use std::{any::Any, cell::RefCell};
use thrum_asset_gpu::{InstancedModel, ModelInstances, ProductLease};
use thrum_render::contribution::FeatureEntry;

#[derive(Clone, Copy)]
pub(super) struct MakeModels(pub(super) fn(Vec<InstancedModel>) -> ModelInstances);

/// A generated model catalog is the only production caller of this link.
pub(super) static MODELS: MakeModels = MakeModels(ModelInstances::new);

/// The screen initializer selected by its TypeId when compiling the callbacks.
/// This is the same constructor a frame calls to install a screen-local value.
pub(super) type Initializer = fn() -> RefCell<Box<dyn Any + Send>>;

/// A declaration supplies this pair for its own kind of screen. The catalog
/// and renderer know neither that screen's contents nor its live platform.
pub(crate) struct Drawn3d<S> {
    pub(super) make: fn(Option<ProductLease>, u32) -> Made<S>,
}

pub(super) type Made<S> = (Box<dyn Write<S>>, Box<dyn FeatureEntry>);

/// A picture's local effects and the records that draw them.
pub(super) trait Write<S>: wgpu::WasmNotSend {
    fn write(&self, screen: &S, catalog: &Assets);
    fn thrown(&self) -> f32;
}
