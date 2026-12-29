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

use crate::SharedGpu;

use super::{
    CompiledPass, DEPTH_FORMAT, GraphColorAttachment, GraphDepthAttachment, GraphTextures,
    MOTION_FORMAT, OffscreenTarget, PreparedSynthetic, REACTIVE_FORMAT, RenderError, SCENE_FORMAT,
    SceneContext, buckets::PipelineClass,
};
use crate::{
    binding,
    device::{PipelineDevice, PipelineInput, RenderPipeline},
    graph::{
        Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
        ResourceId, ResourceScope, TextureKind,
    },
    hook::{Part, SurfaceShaders, Worn},
    pass_key::{PassKey, PipelineRole},
    shaders::wgsl,
};

/// What a pixel of such a surface is made of, packed.
pub const MADE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Uint;
/// How much less of its history a surface keeps whose shader goes on with time.
const REACTIVE: f32 = 0.3;
/// How much nearer a surface is lit in a frame and in a pick, which draws its shape beside it.
const NEARER: [f32; 2] = [1.0, 1.01];

/// A group of bindings that the scene replaces while it runs. Clones share it.
#[derive(Clone)]
pub struct SharedGroup(SharedGpu<wgpu::BindGroup>);

impl SharedGroup {
    fn new(group: wgpu::BindGroup) -> Self {
        Self(SharedGpu::new(group))
    }

    /// The group as the next picture binds it.
    #[must_use]
    pub fn get(&self) -> wgpu::BindGroup {
        self.0.write().clone()
    }

    fn set(&self, group: wgpu::BindGroup) {
        *self.0.write() = group;
    }
}

/// What a contribution needs to draw things with a game's surface shaders.
#[derive(Clone)]
pub struct SurfaceStage {
    /// The shaders and what the picture gives them.
    pub shaders: SurfaceShaders,
    /// A contribution can be prepared before the host inherits its live mesh arena.
    mesh: SharedGpu<[wgpu::Buffer; 2]>,
    /// The scene's own materials at group 2.
    pub materials: SharedGroup,
}

impl SurfaceStage {
    /// Vertices and indices of the same arena, including after an extent change.
    #[must_use]
    pub fn mesh(&self) -> [wgpu::Buffer; 2] {
        self.mesh.write().clone()
    }

    pub(super) fn inherit_mesh(&self, vertices: &wgpu::Buffer, indices: &wgpu::Buffer) {
        *self.mesh.write() = [vertices.clone(), indices.clone()];
    }

    /// The formats of the pass that draws them, with [`MADE_FORMAT`] first.
    pub const TARGETS: [wgpu::TextureFormat; 2] = [MADE_FORMAT, MOTION_FORMAT];
    /// Its depth, reversed.
    pub const DEPTH: wgpu::TextureFormat = DEPTH_FORMAT;

    /// The scene's records, bindings and materials for a shader of such a surface, to stand after
    /// [`crate::hook::SurfaceShader::head`]. With `rule` it holds `laid_surface` for the scene's own
    /// shapes. The camera's view is at group 0. Without `camera` it is a private one, for a shadow.
    #[must_use]
    pub fn library(rule: bool, camera: bool) -> String {
        let mut text = String::from(wgsl!(@file "records/view.wgsl"));
        text.push_str(wgsl!(@file "records/view_aux.wgsl"));
        text.push_str(wgsl!(@file "records/mesh_vertex.wgsl"));
        text.push_str(wgsl!(@file "records/material.wgsl"));
        text.push_str(wgsl!(@drawn ""));
        text.push_str(if camera {
            "@group(0) @binding(0) var<uniform> view: ViewRecord;\n\
             @group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;\n"
        } else {
            "var<private> view: ViewRecord;\nvar<private> view_aux: ViewAuxRecord;\n"
        });
        text.push_str(
            "fn read_surface_material(input: VertexOutput) -> MaterialRecord { return materials[input.material]; }\n",
        );
        text.push_str(wgsl!(@file "synthetic/surfaces/kept.wgsl"));
        if rule {
            text.push_str(&super::laid::library(!camera));
        }
        text
    }
}

/// One of the scene's own rows that wears a game's shader, as it stands in the picture.
#[derive(Clone, Debug)]
pub struct ShadedRow {
    /// Its slot, which a pick names it by.
    pub slot: u32,
    /// Another when something else has the slot.
    pub life: u32,
    /// Its row of the material table.
    pub material: u32,
    /// What it wears.
    pub worn: Worn,
    /// Column by column from its mesh to the world.
    pub transform: [[f32; 4]; 4],
    /// Whether it casts a shadow.
    pub casts_shadow: bool,
    /// Whether its back is drawn too.
    pub two_sided: bool,
    /// The box round its mesh.
    pub mesh_box: [[f32; 3]; 2],
    /// Its triangles among the scene's indices.
    pub indices: std::ops::Range<u32>,
    /// The vertex that its indices count from.
    pub base_vertex: i32,
}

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
    pub(super) stage: SurfaceStage,
    pub(super) lighting: Lighting,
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

impl Prepared {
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
        let uint = |binding, sample_type| {
            binding::texture(
                binding,
                wgpu::ShaderStages::FRAGMENT,
                sample_type,
                wgpu::TextureViewDimension::D2,
            )
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shaded surfaces"),
            entries: &[
                uint(0, wgpu::TextureSampleType::Uint),
                uint(1, wgpu::TextureSampleType::Float { filterable: false }),
                uint(2, wgpu::TextureSampleType::Depth),
                binding::uniform(3, wgpu::ShaderStages::FRAGMENT, 16),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("light on shaded surfaces"),
            bind_group_layouts: &[Some(view), Some(light), Some(&layout)],
            immediate_size: 0,
        });
        let pipeline = |forward: &str| {
            let module = crate::shaders::compile_effect(
                device,
                "light on shaded surfaces",
                lit_source(forward, in_shadow),
            );
            device.render(&wgpu::RenderPipelineDescriptor {
                label: Some("light on shaded surfaces"),
                layout: Some(&pipeline_layout),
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
                    targets: &[SCENE_FORMAT, MOTION_FORMAT, REACTIVE_FORMAT]
                        .map(|format| Some(format.into())),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        Self {
            stage: SurfaceStage {
                shaders,
                mesh: SharedGpu::new(arena.map(Clone::clone)),
                materials: SharedGroup::new(materials.clone()),
            },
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
        self.stage.materials.set(group.clone());
    }
}

impl Lighting {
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

/// Declare the images and the pass that fills them, and what the light step reads of them. `reads` is what
/// the scene's things are drawn from.
pub(super) fn append_graph(
    graph: &mut FrameGraph,
    keys: &mut std::collections::BTreeSet<PipelineKey>,
    base: PipelineKey,
    [width, height]: [u32; 2],
    reads: Vec<Access>,
    simulate: &[usize],
    forward: &mut Vec<Access>,
) -> Result<Resources, RenderError> {
    let mut accesses = reads;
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
    let key = PipelineRole::ShadedSurfaces.key(base);
    keys.insert(key);
    let pass = graph.declare(
        PassKey::ShadedSurfaces,
        PassBody {
            scope: PassScope::View(1),
            pipeline: Some(key),
            accesses,
            external_side_effect: false,
        },
    );
    for &before in simulate {
        graph.dependency(before, pass)?;
    }
    Ok(resources)
}

impl PreparedSynthetic {
    /// Take in what the things of this picture wear, before its rows are laid out.
    pub(super) fn follow_surfaces(&mut self, queue: &wgpu::Queue) {
        if let Some(surfaces) = &self.surfaces {
            surfaces.show(queue);
            if let Some(route) = &mut self.bucket_route {
                route.follow_parts(&surfaces.stage.shaders);
            }
        }
    }

    /// What rays meet of a row that would answer to `mask`. A shadow with holes, or of a shape that moves
    /// its points, is drawn round the lamps instead of traced.
    pub(super) fn met_by_rays(&self, row: &crate::abi::InstanceRecord, mask: u8) -> u8 {
        let part = self.bucket_route.as_ref().map(|route| route.part_of(row));
        if part == Some(Part::Shaped) {
            mask & !crate::contribution::RAY_MASK_CAST_SHADOW
        } else {
            mask
        }
    }

    /// The scene's rows that a contribution draws in the scene's place, as they stand in this picture.
    pub(super) fn shaded_rows(&self) -> Vec<ShadedRow> {
        let (Some(surfaces), Some(route)) = (&self.surfaces, &self.bucket_route) else {
            return Vec::new();
        };
        if !route.has_shaded() {
            return Vec::new();
        }
        let alpha = self.history.presentation_alpha();
        let rows = self.instance_upload.active_rows();
        rows.filter(|(_, row)| route.part_of(row) != Part::Plain)
            .filter_map(|(slot, row)| {
                let mesh = self.mesh_arena.row(route.mesh_for_slot(slot))?;
                let (indices, base_vertex) = route.range_for_slot(slot);
                Some(ShadedRow {
                    slot,
                    life: row.generation(),
                    material: row.material(),
                    worn: surfaces.stage.shaders.worn(row.material() as usize)?,
                    transform: row.presented(alpha),
                    casts_shadow: row.casts_shadow(),
                    two_sided: PipelineClass::of(row) != PipelineClass::Ordinary,
                    mesh_box: mesh.bounds,
                    indices,
                    base_vertex,
                })
            })
            .collect()
    }
}

impl SceneContext<'_> {
    pub(super) fn shaded_surfaces(&mut self, compiled: &CompiledPass) -> Result<(), RenderError> {
        let Some(contribution) = self.contribution.as_deref() else {
            return Ok(());
        };
        if !contribution.shades() {
            return Ok(());
        }
        let (ids, target) = self
            .graph_ids
            .surfaces
            .as_ref()
            .zip(self.target.surfaces.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        let colour = |resource, view| {
            Some(GraphColorAttachment {
                resource,
                range: 0..1,
                view,
                clear: wgpu::Color::TRANSPARENT,
            })
        };
        let mut pass = compiled
            .begin_render(
                self.encoder,
                [
                    colour(&ids.made, &target.views[0]),
                    colour(&ids.motion, &target.views[1]),
                ],
                Some(GraphDepthAttachment {
                    resource: &ids.depth,
                    range: 0..1,
                    view: &target.views[2],
                    clear: 0.0,
                    renewed: false,
                }),
                self.generation,
                self.timings.as_deref_mut(),
            )?
            .ok_or(RenderError::GraphPassMismatch)?;
        self.target.set_drawn_viewport(&mut pass);
        self.prepared
            .bind_view(&mut pass, self.target, &self.target.view_bind_group);
        contribution.draw_shaded(&mut pass);
        Ok(())
    }
}

impl PreparedSynthetic {
    /// Light what the pass before kept, in the forward pass or, `picked`, in a pick of its picture.
    pub(super) fn light_shaded(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        view_group: &wgpu::BindGroup,
        exposure_side: usize,
        picked: bool,
    ) -> Result<(), RenderError> {
        let (Some(surfaces), Some(kept)) = (&self.surfaces, &target.surfaces) else {
            return Ok(());
        };
        let [wet, dry] = &surfaces.lighting.pipelines;
        let pipeline = dry.as_ref().filter(|_| self.draws_dry_material());
        let pipeline = pipeline
            .or(wet.as_ref())
            .ok_or(RenderError::GraphPassMismatch)?;
        pass.set_pipeline(pipeline);
        self.bind_view(pass, target, view_group);
        self.bind_forward_lighting(pass, target, exposure_side)?;
        pass.set_bind_group(2, &kept.groups[usize::from(picked)], &[]);
        pass.draw(0..3, 0..1);
        Ok(())
    }

    fn bind_view(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &OffscreenTarget,
        group: &wgpu::BindGroup,
    ) {
        let offset = self.view_stride * u32::from(target.frame_revision & 1 != 0);
        let bound = if self.bucket_route.is_some() { 2 } else { 1 };
        pass.set_bind_group(0, group, &[offset, 0][..bound]);
    }
}

#[cfg(test)]
mod tests;
