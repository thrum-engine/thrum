//! Surfaces that a game's own shaders make ([`crate::hook::SurfaceShader`]).
//!
//! What wears one is drawn into images of its own before the light step: what each pixel is made of, how it
//! moves and how far off it is. One draw then lights them all, with the scene's own light step, among the
//! scene's other opaque things. A game's function therefore stands in a small shader that compiles in the
//! time of a few frames, and the large one that knows every light is compiled once, whatever is saved.
//!
//! The scene's own things are drawn there by a contribution, which [`ShadedRow`] tells of them, because
//! people and models have to be drawn there too and the shadow of a surface with holes is the game's shader
//! once more.

mod stage;
pub use stage::{MADE_FORMAT, ShadedRow, SharedGroup, SurfaceStage};

use super::recording::PassRecording;
use crate::{
    binding,
    device::{PipelineDevice, PipelineInput, RenderPipeline},
    error::RenderError,
    graph::{
        Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
        ResourceId, ResourceScope, TextureKind,
    },
    graph::{GraphColorAttachment, GraphDepthAttachment, GraphTextures},
    hook::SurfaceShaders,
    pass_key::PassKey,
    render_config::{DEPTH_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT, SCENE_FORMAT},
    shaders::wgsl,
};

/// How much less of its history a surface keeps whose shader goes on with time.
const REACTIVE: f32 = 0.3;
/// How much nearer a surface is lit in a frame and in a pick, which draws its shape beside it.
const NEARER: [f32; 2] = [1.0, 1.01];

/// The images that one picture's surfaces are kept in.
#[derive(Clone)]
pub(super) struct Resources {
    made: ResourceId,
    motion: ResourceId,
    depth: ResourceId,
}

/// The light on such surfaces, prepared with a scene that may have some.
#[derive(Clone)]
pub(super) struct Lighting {
    layout: PipelineInput<wgpu::BindGroupLayout>,
    /// What the shader reads in a frame and in a pick.
    glow: [wgpu::Buffer; 2],
    /// With the scene's wetness, and without where it may be dry.
    pipelines: [Option<RenderPipeline>; 2],
}

pub(super) struct Prepared {
    stage: SurfaceStage,
    lighting: Lighting,
}

/// The views of one target's images.
pub(super) struct Target {
    views: [wgpu::TextureView; 3],
    /// For a frame, and for a pick of it.
    groups: [wgpu::BindGroup; 2],
}

/// The forward shader with the entries that light kept surfaces.
pub(crate) fn lit_source(forward: &str, in_shadow: bool) -> String {
    format!(
        "{forward}\nconst SHADED_IN_SHADOW: bool = {in_shadow};\nconst SHADED_REACTIVE: f32 = {REACTIVE:?};\n{}{}",
        wgsl!(@file "synthetic/surfaces/kept.wgsl"),
        wgsl!(@file "synthetic/surfaces/resolve.wgsl")
    )
}

/// The same resolve for a camera that supplies motion and reactivity and one
/// that only needs the lit colour and depth.
fn lit_pipeline<const N: usize>(
    device: &PipelineDevice,
    pipeline_layout: &wgpu::PipelineLayout,
    forward: &str,
    in_shadow: bool,
    targets: [wgpu::TextureFormat; N],
) -> RenderPipeline {
    let module = crate::shaders::compile_effect(
        device,
        "light on shaded surfaces",
        lit_source(forward, in_shadow),
    );
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some("light on shaded surfaces"),
        layout: Some(pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("shaded_screen"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH_FORMAT,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("shaded_lit"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &targets.map(|format| Some(format.into())),
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// The secondary view checks this same group before constructing the resolve pipeline.
pub(super) fn lighting_entries() -> [wgpu::BindGroupLayoutEntry; 4] {
    let uint = |binding, sample_type| {
        binding::texture(
            binding,
            wgpu::ShaderStages::FRAGMENT,
            sample_type,
            wgpu::TextureViewDimension::D2,
        )
    };
    [
        uint(0, wgpu::TextureSampleType::Uint),
        uint(1, wgpu::TextureSampleType::Float { filterable: false }),
        uint(2, wgpu::TextureSampleType::Depth),
        binding::uniform(3, wgpu::ShaderStages::FRAGMENT, 16),
    ]
}

impl Prepared {
    pub(super) fn stage(&self) -> &SurfaceStage {
        &self.stage
    }

    pub(super) fn lighting(&self) -> &Lighting {
        &self.lighting
    }

    pub(super) fn bind_pipeline(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        dry_material: bool,
    ) -> Result<(), RenderError> {
        let [wet, dry] = &self.lighting.pipelines;
        let pipeline = dry
            .as_ref()
            .filter(|_| dry_material)
            .or(wet.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        pass.set_pipeline(pipeline);
        Ok(())
    }

    /// `forward` and `dry` are the scene's own shaders, and `groups` its view and its light.
    pub(super) fn new(
        device: &PipelineDevice,
        shaders: SurfaceShaders,
        arena: [&wgpu::Buffer; 2],
        materials: &wgpu::BindGroup,
        (forward, dry): (&str, Option<&str>),
        in_shadow: bool,
        [view, light]: [&wgpu::BindGroupLayout; 2],
    ) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shaded surfaces"),
            entries: &lighting_entries(),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("light on shaded surfaces"),
            bind_group_layouts: &[Some(view), Some(light), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |forward: &str| {
            lit_pipeline(
                device,
                &pipeline_layout,
                forward,
                in_shadow,
                [SCENE_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT],
            )
        };
        Self {
            stage: SurfaceStage::new(shaders, arena, materials),
            lighting: Lighting {
                pipelines: [Some(pipeline(forward)), dry.map(pipeline)],
                layout,
                glow: [(); 2].map(|()| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("light of shaded surfaces"),
                        size: 16,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                }),
            },
        }
    }

    pub(super) fn show(&self, queue: &wgpu::Queue) {
        let [shape, model] = self.stage.shaders.picture().glow;
        for (buffer, nearer) in self.lighting.glow.iter().zip(NEARER) {
            queue.write_buffer(
                buffer,
                0,
                bytemuck::bytes_of(&crate::records::ShadedLight {
                    glow: [shape, model, nearer, 0.0],
                }),
            );
        }
    }

    pub(super) fn follow_materials(&self, group: &wgpu::BindGroup) {
        self.stage.update_materials(group);
    }
}

impl Lighting {
    pub(super) fn secondary_pipeline(
        &self,
        device: &PipelineDevice,
        [view, light]: [&wgpu::BindGroupLayout; 2],
        forward: &str,
        in_shadow: bool,
    ) -> RenderPipeline {
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("light on secondary shaded surfaces"),
            bind_group_layouts: &[Some(view), Some(light), Some(&self.layout)],
            immediate_size: 0,
        });
        lit_pipeline(device, &layout, forward, in_shadow, [SCENE_FORMAT])
    }

    pub(super) fn target(
        &self,
        device: &wgpu::Device,
        textures: &GraphTextures,
        ids: &Resources,
    ) -> Result<Target, RenderError> {
        let view = |id| {
            let texture = textures.texture(id).ok_or(RenderError::GraphPassMismatch)?;
            Ok::<_, RenderError>(texture.create_view(&wgpu::TextureViewDescriptor::default()))
        };
        let views = [view(&ids.made)?, view(&ids.motion)?, view(&ids.depth)?];
        let groups = self.glow.each_ref().map(|glow| {
            let kept = views.iter().map(wgpu::BindingResource::TextureView);
            let entries: Vec<_> = (0..)
                .zip(kept.chain([glow.as_entire_binding()]))
                .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shaded surfaces"),
                layout: &self.layout,
                entries: &entries,
            })
        });
        Ok(Target { views, groups })
    }
}

/// The same geometry and contribution inputs for every camera. Each camera
/// adds its own view uniforms before declaring its pass.
#[derive(Clone)]
pub(super) struct Draws<'a> {
    pub(super) reads: Vec<Access>,
    pub(super) simulate: &'a [usize],
}

impl Draws<'_> {
    /// Declare the images, the pass that fills them and the opaque draw's reads.
    pub(super) fn append_graph(
        self,
        graph: &mut FrameGraph,
        keys: &mut std::collections::BTreeSet<PipelineKey>,
        (base, secondary): (PipelineKey, Option<usize>),
        [width, height]: [u32; 2],
        forward: &mut Vec<Access>,
    ) -> Result<Resources, RenderError> {
        let mut accesses = self.reads;
        let mut image = |format, kind| {
            let id = graph.resource(
                ResourceDescriptor::Texture {
                    dimension: TextureKind::D2,
                    width,
                    height,
                    layers: 1,
                    mips: 1,
                    samples: 1,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                        | wgpu::TextureUsages::TEXTURE_BINDING,
                },
                ResourceScope::Transient,
            )?;
            accesses.push(Access {
                view: None,
                resource: id.clone(),
                range: 0..1,
                kind: AccessKind::AttachmentClear,
                store: true,
            });
            forward.push(Access::new(id.clone(), 0..1, kind));
            Ok::<_, RenderError>(id)
        };
        let resources = Resources {
            made: image(MADE_FORMAT, AccessKind::SampledRead)?,
            motion: image(MOTION_FORMAT, AccessKind::SampledRead)?,
            depth: image(DEPTH_FORMAT, AccessKind::SampledRead)?,
        };
        let (camera, scope) = match secondary {
            Some(index) => (
                PassKey::Secondary {
                    view: crate::pass_key::pass_index(index),
                    stage: crate::pass_key::SecondaryStage::Surfaces,
                },
                PassScope::View(index as u64 + 2),
            ),
            None => (PassKey::ShadedSurfaces, PassScope::View(1)),
        };
        let key = camera
            .pipeline_role()
            .ok_or(RenderError::GraphPassMismatch)?
            .key(base);
        keys.insert(key);
        let pass = graph.declare(
            camera,
            PassBody {
                scope,
                pipeline: Some(key),
                accesses,
                external_side_effect: false,
            },
        );
        for &before in self.simulate {
            graph.dependency(before, pass)?;
        }
        Ok(resources)
    }
}

impl Target {
    pub(super) fn begin<'a>(
        &self,
        ids: &Resources,
        recording: PassRecording<'a>,
    ) -> Result<wgpu::RenderPass<'a>, RenderError> {
        let colour = |resource, view| {
            Some(GraphColorAttachment {
                resource,
                range: 0..1,
                view,
                clear: wgpu::Color::TRANSPARENT,
            })
        };
        recording.render(
            [
                colour(&ids.made, &self.views[0]),
                colour(&ids.motion, &self.views[1]),
            ],
            Some(GraphDepthAttachment {
                resource: &ids.depth,
                range: 0..1,
                view: &self.views[2],
                clear: 0.0,
                renewed: false,
            }),
        )
    }

    pub(super) fn light(&self, pass: &mut wgpu::RenderPass<'_>, picked: bool) {
        pass.set_bind_group(2, &self.groups[usize::from(picked)], &[]);
        pass.draw(0..3, 0..1);
    }
}

#[cfg(test)]
mod tests;
