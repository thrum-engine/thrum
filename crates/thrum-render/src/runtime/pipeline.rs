//! Pipelines as a device site returns them.

use std::borrow::Cow;

use thrum_core::noted::{Notes, Work};

use super::PipelineDevice;

impl PipelineDevice {
    /// Route pipeline timings to this run across device replacements.
    pub fn follow(&self, run: &Notes) {
        self.observer().follow(run);
    }

    /// Say how long a pipeline took to somebody who wonders why a picture came late.
    fn build<T>(&self, label: wgpu::Label<'_>, run: impl FnOnce() -> T) -> T {
        let name = || Cow::Owned(label.unwrap_or("a pipeline without a name").to_owned());
        let notes = self.observer().current();
        notes.time(Work::Shader, name, run)
    }
}

/// A render pipeline made by [`PipelineDevice::render`] or [`PipelineDevice::mesh`]. It is wgpu's own type
/// except in a build that [reloads shaders](crate::live_shaders), where it follows its shaders.
#[cfg(not(live_shaders))]
pub type RenderPipeline = wgpu::RenderPipeline;
/// A compute pipeline made by [`PipelineDevice::compute`]. It is wgpu's own type except in a build that
/// [reloads shaders](crate::live_shaders), where it follows its shaders.
#[cfg(not(live_shaders))]
pub type ComputePipeline = wgpu::ComputePipeline;
/// A render pipeline made by [`PipelineDevice::render`] or [`PipelineDevice::mesh`].
#[cfg(live_shaders)]
pub type RenderPipeline = crate::live_shaders::Live<wgpu::RenderPipeline>;
/// A compute pipeline made by [`PipelineDevice::compute`].
#[cfg(live_shaders)]
pub type ComputePipeline = crate::live_shaders::Live<wgpu::ComputePipeline>;

impl PipelineDevice {
    /// Create a render pipeline, and record it where this build counts creations.
    #[inline]
    pub fn render(&self, desc: &wgpu::RenderPipelineDescriptor<'_>) -> RenderPipeline {
        let pipeline = self.build(desc.label, || self.create_render(desc));
        #[cfg(live_shaders)]
        let pipeline = crate::live_shaders::render(self, desc, pipeline);
        pipeline
    }

    /// Create a compute pipeline, and record it where this build counts creations.
    #[inline]
    pub fn compute(&self, desc: &wgpu::ComputePipelineDescriptor<'_>) -> ComputePipeline {
        let pipeline = self.build(desc.label, || self.create_compute(desc));
        #[cfg(live_shaders)]
        let pipeline = crate::live_shaders::compute(self, desc, pipeline);
        pipeline
    }

    /// Create a mesh pipeline, and record it where this build counts creations.
    #[inline]
    pub fn mesh(&self, desc: &wgpu::MeshPipelineDescriptor<'_>) -> RenderPipeline {
        let pipeline = self.build(desc.label, || self.create_mesh(desc));
        #[cfg(live_shaders)]
        let pipeline = crate::live_shaders::mesh(self, desc, pipeline);
        pipeline
    }
}
