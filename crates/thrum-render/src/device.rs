//! Device facts, pipeline creation and retained products. They have no dependency on a scene.

#[cfg(feature = "creation-counters")]
pub(crate) mod creation;
#[cfg(not(feature = "creation-counters"))]
pub(crate) mod creation_off;
#[cfg(not(feature = "creation-counters"))]
pub(crate) use creation_off as creation;

#[cfg(feature = "test-support")]
pub(crate) mod audit;
pub(crate) mod draws;
mod observer;
mod pool;
pub(crate) mod queries;
#[cfg(all(
    feature = "creation-counters",
    any(target_os = "macos", target_os = "ios")
))]
pub(crate) mod timestamp;
pub use pool::{DeviceGeneration, DevicePool, PoolLease, ProductSerial};
mod preparation_inputs;
pub use creation::PipelineDevice;
pub use preparation_inputs::PipelineInput;

/// The adapter facts admitted by this request. A restricted copy can narrow them without
/// reissuing a device or changing the identity of resources already on the GPU.
#[derive(Clone, Debug)]
pub struct DeviceCapabilities {
    adapter: wgpu::AdapterInfo,
    features: wgpu::Features,
    limits: wgpu::Limits,
    downlevel: Option<wgpu::DownlevelFlags>,
    unified_memory: Option<bool>,
}

impl DeviceCapabilities {
    pub(crate) fn capture(
        device: &wgpu::Device,
        adapter: wgpu::AdapterInfo,
        downlevel: Option<wgpu::DownlevelFlags>,
    ) -> Self {
        Self {
            adapter,
            features: device.features(),
            limits: device.limits(),
            downlevel,
            unified_memory: None,
        }
    }
    /// The adapter whose device is in use.
    #[must_use]
    pub const fn adapter(&self) -> &wgpu::AdapterInfo {
        &self.adapter
    }
    /// Enabled features, excluding any offered but not requested.
    #[must_use]
    pub const fn features(&self) -> wgpu::Features {
        self.features
    }
    /// Limits negotiated at device request.
    #[must_use]
    pub const fn limits(&self) -> &wgpu::Limits {
        &self.limits
    }
    /// Downlevel support when an adapter was retained.
    #[must_use]
    pub const fn downlevel(&self) -> Option<wgpu::DownlevelFlags> {
        self.downlevel
    }
    /// Native unified memory, when reported by the device.
    #[must_use]
    pub const fn unified_memory(&self) -> Option<bool> {
        self.unified_memory
    }
    pub(crate) fn set_unified_memory(&mut self, value: Option<bool>) {
        self.unified_memory = value;
    }
    pub(crate) fn deny_downlevel(&mut self, flags: wgpu::DownlevelFlags) {
        if let Some(enabled) = &mut self.downlevel {
            enabled.remove(flags);
        }
    }
}
