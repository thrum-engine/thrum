//! One checked pass, its encoder and the matching optional timestamp recorder.

use crate::{
    error::RenderError,
    graph::{CompiledPass, GraphColorAttachment, GraphDepthAttachment},
    timing::GpuTimings,
};

pub(super) struct PassRecording<'a> {
    pass: &'a CompiledPass,
    encoder: &'a mut wgpu::CommandEncoder,
    generation: u64,
    timings: Option<&'a mut GpuTimings>,
}

impl<'a> PassRecording<'a> {
    pub(super) fn new(
        pass: &'a CompiledPass,
        encoder: &'a mut wgpu::CommandEncoder,
        generation: u64,
        timings: Option<&'a mut GpuTimings>,
    ) -> Self {
        Self {
            pass,
            encoder,
            generation,
            timings,
        }
    }

    pub(super) fn render<const N: usize>(
        self,
        colors: [Option<GraphColorAttachment<'_>>; N],
        depth: Option<GraphDepthAttachment<'_>>,
    ) -> Result<wgpu::RenderPass<'a>, RenderError> {
        self.pass
            .begin_render(self.encoder, colors, depth, self.generation, self.timings)?
            .ok_or(RenderError::GraphPassMismatch)
    }

    pub(super) fn compute(self) -> Result<wgpu::ComputePass<'a>, RenderError> {
        self.pass
            .begin_compute(self.encoder, self.generation, self.timings)?
            .ok_or(RenderError::GraphPassMismatch)
    }
}
