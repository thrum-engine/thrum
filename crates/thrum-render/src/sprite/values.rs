//! Values a game gives its sprite shader (RENDER-2D mechanism 11): the two clocks every hook
//! may read as `thrum.time` and `thrum.scene_time`, and the fields of the one `Inputs` struct a
//! hook may declare, read as `inputs.<field>`.
//!
//! The engine owns the binding. One uniform buffer holds the clocks at its start and the
//! block of values at [`INPUTS_OFFSET`] (zero without clocks). The clocks are written when they change; the block is
//! packed in the layout of the shader the pass is drawing with and written whole when a byte
//! of it changed. Setting a value therefore compiles and creates nothing, and a hook reading neither has no buffer.

use crate::hook::{BLOCK, Declared, HookValue, pack_shader_inputs};

/// The binding of the clocks in a hooked sprite pass.
pub(super) const CLOCKS_BINDING: u32 = 14;
/// The binding of the game's `Inputs` in a hooked sprite pass.
pub(super) const INPUTS_BINDING: u32 = 15;
/// Bytes of the clocks' binding: two seconds and two pad words.
pub(super) const CLOCKS_BYTES: u64 = 16;
/// Where the block of values begins in the buffer, at WebGPU's default uniform offset alignment.
pub(super) const INPUTS_OFFSET: u64 = 256;
/// Bytes of the block of values: sixteen fields of at most 16 bytes each.
pub(super) const INPUTS_BYTES: u64 = 256;
const _: () = assert!(INPUTS_BYTES == BLOCK as u64 && CLOCKS_BYTES == 16);

/// The clocks every hook reads with no declaration of its own.
pub(super) const CLOCKS: &str = "struct ThrumClocks { time: f32, scene_time: f32, }\n\
@group(1) @binding(14) var<uniform> thrum: ThrumClocks;\n";
/// The game's values, declared only for a hook whose file declares `Inputs`.
pub(super) const INPUTS: &str = "@group(1) @binding(15) var<uniform> inputs: Inputs;\n";

/// The engine's declarations a hook's module is composed with, placed after the hook so its
/// lines keep their numbers.
pub(super) fn declarations(declared: &Declared) -> String {
    let mut text = String::new();
    if declared.clocks.contains(&true) {
        text.push_str(CLOCKS);
    }
    if declared.inputs.is_some() {
        text.push_str(INPUTS);
    }
    if declared.noise {
        text.push_str(crate::hook::NOISE);
    }
    text
}

/// A picture's clocks and the values its frame functions left for the scene's sprite shader.
#[derive(Clone, Copy, Debug, Default)]
pub struct SpritePictureShader<'a> {
    /// This screen's clock in seconds, which runs through a pause.
    pub time: f32,
    /// The scene's clock at the picture's own moment, which stands in a pause.
    pub scene_time: f32,
    /// The values set for the shader the scene draws with. A field with no value reads zero,
    /// and a value whose field the shader lacks, or has with another width, is left out.
    pub inputs: &'a [HookValue<'a>],
}

/// A hook's optional second group. Group zero stays compatible across every
/// scene and reload. The packed block exists only for a shader declaring Inputs.
pub(super) struct ShaderValues {
    pub(super) group: wgpu::BindGroup,
    buffer: wgpu::Buffer,
    clocks: Option<[f32; 4]>,
    block: Option<Box<[u8; BLOCK]>>,
}

impl Declared {
    fn inputs_offset(&self) -> u64 {
        if self.clocks.contains(&true) {
            INPUTS_OFFSET
        } else {
            0
        }
    }

    fn size(&self) -> u64 {
        if self.inputs.is_some() {
            self.inputs_offset() + INPUTS_BYTES
        } else if self.clocks.contains(&true) {
            CLOCKS_BYTES
        } else {
            0
        }
    }

    pub(super) fn prepare(
        &self,
        device: &crate::runtime::DeviceSite,
    ) -> Option<(
        crate::runtime::PipelineInput<wgpu::BindGroupLayout>,
        Box<ShaderValues>,
    )> {
        if self.size() == 0 {
            return None;
        }
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("sprite shader values"),
            size: self.size(),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut layout = Vec::new();
        let mut entries = Vec::new();
        let mut bind = |binding, offset, size| {
            layout.push(crate::binding::uniform(
                binding,
                wgpu::ShaderStages::FRAGMENT,
                size,
            ));
            entries.push(wgpu::BindGroupEntry {
                binding,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &buffer,
                    offset,
                    size: wgpu::BufferSize::new(size),
                }),
            });
        };
        if self.clocks.contains(&true) {
            bind(CLOCKS_BINDING, 0, CLOCKS_BYTES);
        }
        if self.inputs.is_some() {
            bind(INPUTS_BINDING, self.inputs_offset(), INPUTS_BYTES);
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("sprite shader values"),
            entries: &layout,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("sprite shader values"),
            layout: &layout,
            entries: &entries,
        });
        Some((
            layout,
            Box::new(ShaderValues {
                buffer,
                group,
                clocks: None,
                block: self.inputs.as_ref().map(|_| Box::new([0; BLOCK])),
            }),
        ))
    }
}

impl ShaderValues {
    /// New WebGPU buffers read zero, so an unset block needs no initial write.
    pub(super) fn upload(
        &mut self,
        queue: &wgpu::Queue,
        picture: SpritePictureShader<'_>,
        declared: &Declared,
    ) -> usize {
        let mut bytes = 0;
        if declared.clocks.contains(&true) {
            let clocks = [
                if declared.clocks[0] {
                    picture.time
                } else {
                    0.0
                },
                if declared.clocks[1] {
                    picture.scene_time
                } else {
                    0.0
                },
                0.0,
                0.0,
            ];
            if self.clocks != Some(clocks) {
                queue.write_buffer(&self.buffer, 0, bytemuck::cast_slice(&clocks));
                self.clocks = Some(clocks);
                bytes += 16;
            }
        }
        if let (Some(fields), Some(block)) = (&declared.inputs, &mut self.block) {
            let mut scratch = [0; BLOCK];
            pack_shader_inputs(fields, picture.inputs, &mut scratch);
            if **block != scratch {
                queue.write_buffer(&self.buffer, declared.inputs_offset(), &scratch);
                **block = scratch;
                bytes += BLOCK;
            }
        }
        bytes
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::hook::{Function, HookError, scan as scan_file};

    fn scan(name: &str, hook: &str) -> Result<Declared, HookError> {
        scan_file(name, hook, Function::Sprite)
    }

    #[test]
    fn fields_follow_the_uniform_layout() {
        let declared = scan(
            "a.wgsl",
            "struct Inputs { a: f32, b: vec2<f32>, c: vec3f, d: f32, e: vec4<f32> }\n",
        )
        .unwrap();
        let offsets: Vec<_> = declared
            .inputs
            .unwrap()
            .iter()
            .map(|field| (field.name.clone(), field.offset))
            .collect();
        assert_eq!(
            offsets,
            [("a", 0), ("b", 8), ("c", 16), ("d", 28), ("e", 32)].map(|(n, o)| (n.into(), o))
        );
    }

    #[test]
    fn comments_hide_words() {
        let declared = scan("a.wgsl", "// thrum var\n/* struct Inputs { a: i32 } */\n").unwrap();
        assert!(declared.clocks == [false; 2] && declared.inputs.is_none());
    }

    #[test]
    fn hooks_owning_the_name_keep_both_original_compositions() {
        use crate::sprite::SpriteShader;
        for (prefix, body) in [
            (
                "fn thrum(x:f32)->f32 {return sin(x);}",
                "return s.color * thrum(s.world_xy.x);",
            ),
            ("const thrum = 0.5;", "return s.color * thrum;"),
            (
                "struct T { time:f32, }",
                "let thrum = T(0.5); return s.color * thrum.time;",
            ),
            ("struct T { thrum:f32, }", "return s.color * T(0.5).thrum;"),
            (
                "fn f(thrum:f32)->f32 {return thrum;}",
                "return s.color * f(0.5);",
            ),
            ("", "return s.color;"),
        ] {
            let code = format!("{prefix} fn shade_sprite(s:SpriteSample)->vec4f {{ {body} }}");
            let shader = SpriteShader::new("legacy", &code).unwrap();
            assert_eq!(shader.source(), SpriteShader::compose(&code));
            assert_eq!(shader.lit_source(), SpriteShader::compose_lit(&code));
            assert_eq!(scan("legacy", &code).unwrap().size(), 0);
        }
    }

    #[test]
    fn only_a_free_clock_reference_requests_a_binding() {
        let hook = "fn f(thrum:f32)->f32 {return thrum;}
            fn shade_sprite(s:SpriteSample)->vec4f {
                { let thrum = 1.0; }
                return s.color * thrum /* time */ . scene_time;
            }";
        crate::sprite::SpriteShader::new("clock", hook).unwrap();
        let declared = scan("clock", hook).unwrap();
        assert_eq!(declared.clocks, [false, true]);
        assert_eq!(declared.size(), CLOCKS_BYTES);
        let inputs = "struct Inputs { level:f32 }";
        assert_eq!(scan("inputs", inputs).unwrap().size(), INPUTS_BYTES);
        assert_eq!(
            scan("both", &format!("{inputs}{hook}")).unwrap().size(),
            INPUTS_OFFSET + INPUTS_BYTES
        );
    }
}
