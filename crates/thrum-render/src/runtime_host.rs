//! The renderer adapters used by the frame scheduler.

pub(crate) mod admission_trace;
pub(crate) mod camera;
pub(crate) mod device;
pub(crate) mod input;
pub(crate) mod inspection;
pub(crate) mod picture;
pub(crate) mod prepare;
pub(crate) mod quality;
pub(crate) mod receiver;
pub(crate) mod renderer;
pub(crate) mod sample;
pub(crate) mod scene;
pub(crate) mod slot;
pub(crate) mod targets;
pub(crate) mod together;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod visual;
