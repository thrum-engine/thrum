//! Pipeline builders for world sprites, lit fragments and interface glyphs.
//! Both vertex entries consume the same packed row and view records.
pub(super) const PASS: &str = crate::pass_key::PassKey::Sprites.constant_name();
pub(super) const VIEW_BYTES: u64 = size_of::<crate::records::SpriteView>() as u64;

pub(super) fn world(
    device: &crate::device::PipelineDevice,
    format: wgpu::TextureFormat,
    label: &str,
    layout: Option<&wgpu::PipelineLayout>,
    hook: Option<(&super::shader::SpriteShader, u32)>,
    lit: bool,
) -> (
    crate::device::RenderPipeline,
    crate::device::PipelineInput<wgpu::ShaderModule>,
) {
    // A lit scene's variant adds an entry point and the light buffer's binding;
    // a scene that is not lit compiles the module and entry it always did.
    let shader = match (hook, lit) {
        (None, false) => crate::shaders::FlatShader::Sprite.compile(device, label),
        (None, true) => crate::shaders::FlatShader::SpriteLit.compile(device, label),
        (Some((hook, _)), true) => crate::shaders::compile_effect(device, label, hook.lit_source()),
        (Some((hook, _)), false) => crate::shaders::compile_effect(device, label, hook.source()),
    };
    // Retained world slots precede the per-frame rows even when their
    // draw order interleaves. Specialize only the optional hook pipeline.
    let constants = hook.map(|(_, slots)| ("thrum_world_slots", f64::from(slots)));
    let entry = match (hook.is_some(), lit) {
        (true, false) => "shade_world_sprite",
        (true, true) => "shade_world_sprite_lit",
        (false, false) => "fragment",
        (false, true) => "fragment_lit",
    };
    let pipeline = rows(
        device,
        format,
        label,
        layout,
        &shader,
        ("vertex", entry),
        constants.as_slice(),
    );
    (pipeline, shader)
}

/// The pipeline that draws rows as quads with one fragment entry of a sprite module.
pub(super) fn rows(
    device: &crate::device::PipelineDevice,
    format: wgpu::TextureFormat,
    label: &str,
    layout: Option<&wgpu::PipelineLayout>,
    shader: &crate::device::PipelineInput<wgpu::ShaderModule>,
    (vertex, entry): (&str, &str),
    constants: &[(&str, f64)],
) -> crate::device::RenderPipeline {
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout,
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some(vertex),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some(entry),
            compilation_options: wgpu::PipelineCompilationOptions {
                constants,
                ..Default::default()
            },
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}
