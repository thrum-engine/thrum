//! Render state common to indexed and mesh-stage material pipelines.

/// The binding of the cooked clock in the rigid material group, after the scene's six entries,
/// foliage's sample and mask (6, 7), the volume's (8 to 10) and foliage coverage (11).
pub(crate) const CLOCK_BINDING: u32 = 12;
/// One `vec4<f32>` uniform; x holds the committed simulation seconds.
pub(crate) const CLOCK_BYTES: u64 = 16;

/// Scene material entries plus the cooked clock, read only by hooked fragments.
pub(super) fn rigid_material_entries() -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = Vec::from(thrum_render::binding::scene_material_entries());
    entries.push(thrum_render::binding::uniform(
        CLOCK_BINDING,
        wgpu::ShaderStages::FRAGMENT,
        CLOCK_BYTES,
    ));
    entries
}

#[derive(Clone)]
pub(crate) struct MeshSurface {
    pub(crate) layout: thrum_render::runtime::PipelineInput<wgpu::PipelineLayout>,
    pub(crate) fragment_entry: &'static str,
    pub(crate) color_formats: Vec<Option<wgpu::ColorTargetState>>,
    pub(crate) depth_format: wgpu::TextureFormat,
    pub(crate) receiver: bool,
}

impl MeshSurface {
    /// This surface for pipelines with their own `layout`.
    pub(crate) fn with_layout(
        &self,
        layout: thrum_render::runtime::PipelineInput<wgpu::PipelineLayout>,
    ) -> Self {
        Self {
            layout,
            ..self.clone()
        }
    }

    pub(crate) fn depth(&self) -> wgpu::DepthStencilState {
        wgpu::DepthStencilState {
            format: self.depth_format,
            depth_write_enabled: Some(!self.receiver),
            depth_compare: Some(if self.receiver {
                wgpu::CompareFunction::Equal
            } else {
                wgpu::CompareFunction::Greater
            }),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }
    }

    pub(super) fn new(
        layout: thrum_render::runtime::PipelineInput<wgpu::PipelineLayout>,
        fragment_entry: &'static str,
        colors: &[wgpu::TextureFormat],
        depth_format: wgpu::TextureFormat,
    ) -> Self {
        Self {
            layout,
            fragment_entry,
            color_formats: colors
                .iter()
                .map(|&format| {
                    Some(wgpu::ColorTargetState {
                        format,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })
                })
                .collect(),
            depth_format,
            receiver: false,
        }
    }
}

pub(crate) fn cooked_primitive() -> wgpu::PrimitiveState {
    wgpu::PrimitiveState {
        cull_mode: Some(wgpu::Face::Back),
        ..Default::default()
    }
}
