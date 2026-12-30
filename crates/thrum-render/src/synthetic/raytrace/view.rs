//! Display a primary-ray inspection of the same frame's opaque geometry.

use crate::binding;
use crate::device::PipelineDevice;
use crate::graph::GraphColorAttachment;
use crate::{
    error::RenderError,
    render_config::OUTPUT_FORMAT,
    synthetic::{recording::PassRecording, view_uniform::ViewBinding},
};

pub(in crate::synthetic) struct TracedView {
    layout: wgpu::BindGroupLayout,
    pipeline: crate::device::RenderPipeline,
}

impl TracedView {
    pub(in crate::synthetic) fn new(device: &PipelineDevice, view: &wgpu::BindGroupLayout) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("traced view structure layout"),
            entries: &[binding::acceleration_structure(
                0,
                wgpu::ShaderStages::FRAGMENT,
            )],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("traced view pipeline layout"),
            bind_group_layouts: &[Some(view), Some(&layout)],
            immediate_size: 0,
        });
        let shader = crate::features::programs::Shader::RayView.compile(device, "traced geometry");
        let pipeline = device.render(&wgpu::RenderPipelineDescriptor {
            label: Some("traced geometry"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vertex"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: &[],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: OUTPUT_FORMAT,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            layout: layout.into_raw(),
            pipeline,
        }
    }

    pub(super) fn group(&self, device: &wgpu::Device, tlas: &wgpu::Tlas) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("traced view structure"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: tlas.as_binding(),
            }],
        })
    }

    pub(super) fn encode(
        &self,
        group: &wgpu::BindGroup,
        view: ViewBinding<'_>,
        colour: GraphColorAttachment<'_>,
        recording: PassRecording<'_>,
    ) -> Result<(), RenderError> {
        let mut pass = recording.render([Some(colour)], None)?;
        pass.set_pipeline(&self.pipeline);
        view.render(&mut pass, 0);
        pass.set_bind_group(1, group, &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }
}
