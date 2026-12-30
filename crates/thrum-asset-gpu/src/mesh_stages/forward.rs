//! All that a material reload needs from mesh-stage preparation. The view and
//! the writable rejection counters stay with the draw layout.

use crate::material::surface::MeshSurface;
use thrum_render::runtime::PipelineDevice;

pub(super) const GROUP: u32 = 4;
pub(super) const VIEW_BINDING: u32 = 9;
pub(super) const NO_REJECTION_REPORT: &str = "fn cooked_report_rejection(_reason: u32) {}";
#[cfg(feature = "draw-probe")]
pub(super) const CULL_OUTCOMES: u64 = 8; // Kept, six clip planes, normal cone.

#[derive(Clone)]
pub(crate) struct Forward {
    pub(super) pipeline: thrum_render::runtime::PipelineInput<wgpu::PipelineLayout>,
    #[cfg(feature = "draw-probe")]
    pub(super) report_rejections: bool,
}

impl Forward {
    pub(crate) fn compile(
        &self,
        device: &PipelineDevice,
        target: &MeshSurface,
        source: &str,
        mesh_entry: &str,
    ) -> thrum_render::runtime::RenderPipeline {
        let report = NO_REJECTION_REPORT;
        #[cfg(feature = "draw-probe")]
        let report = if self.report_rejections && !target.receiver {
            &format!(
                "@group(4) @binding(7) var<storage, read_write> counts: array<atomic<u32>, {CULL_OUTCOMES}>;
                 fn cooked_report_rejection(reason: u32) {{ atomicAdd(&counts[reason], 1u); }}"
            )
        } else {
            report
        };
        // ViewRecord belongs to the composed renderer shader. The alias
        // uses the renderer's existing uniform, without a cooked upload ABI.
        let shader = format!(
            "enable wgpu_mesh_shader;\n{source}
             @group({GROUP}) @binding({VIEW_BINDING}) var<uniform> mesh_view: ViewRecord;\n{}\n{}\n{}\n{report}",
            include_str!("../meshlet_cull.wgsl"),
            include_str!("../mesh_stage_streams.wgsl"),
            include_str!("../mesh_stages.wgsl"),
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cooked mesh stages"),
            source: wgpu::ShaderSource::Wgsl(shader.into()),
        });
        device.mesh(&wgpu::MeshPipelineDescriptor {
            label: Some("cooked mesh stages"),
            layout: Some(&self.pipeline),
            task: Some(wgpu::TaskState {
                module: &module,
                entry_point: Some("cooked_object"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            mesh: wgpu::MeshState {
                module: &module,
                entry_point: Some(mesh_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some(target.fragment_entry),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &target.color_formats,
            }),
            primitive: crate::material::surface::cooked_primitive(),
            depth_stencil: Some(target.depth()),
            multisample: wgpu::MultisampleState::default(),
            multiview: None,
            cache: None,
        })
    }
}
