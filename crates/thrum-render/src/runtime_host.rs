//! The renderer adapters used by the frame scheduler.

pub(crate) mod camera;
pub(crate) mod device;
mod entry;
pub(crate) mod input;
pub(crate) mod inspection;
pub(crate) mod picture;
pub(crate) mod prepare;
pub(crate) mod quality;
pub(crate) mod receiver;
pub(crate) mod renderer;
pub(crate) mod scene;
pub(crate) mod targets;
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod visual;
