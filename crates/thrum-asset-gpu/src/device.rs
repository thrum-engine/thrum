//! Device handle sharing and states of asynchronous readback buffers.

use std::sync::Arc;

/// A native loader can pass a device product to the render thread.
/// Browser handles stay on the one thread that owns the WebGPU device.
pub(crate) fn share_device<T: wgpu::WasmNotSendSync>(value: T) -> Arc<T> {
    Arc::new(value)
}

pub(crate) const IDLE: u8 = 0;
pub(crate) const MAPPING: u8 = 1;
pub(crate) const MAPPED: u8 = 2;
