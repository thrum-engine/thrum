mod casts;
mod far;
mod poses;
mod requests;
use poses::{Header, PaletteJoint, Poses, presented};
use requests::Visible;
use std::cell::{Cell, RefCell};
use std::sync::Arc;
use thrum_animation::Tier;

use glam::{Mat4, Quat, Vec3};
use thrum_asset::animation::SkinVertex;
use thrum_render::{
    binding,
    contribution::{
        CasterChanges, CasterTargets, ContributionFrame, SceneShadowSurface, SceneSurface,
        SecondaryShadowCascade, SecondaryViewFrame, ShadowBounds, SunLayerKey,
    },
    runtime::PipelineDevice,
};

use super::{
    AnimationSample, AnimationStats, DeformedVertex, SkinnedPlacement, SkinningPath,
    SkinningSelection, resident::Resident, selection::COMPUTE_WORKGROUP_SIZE,
};

use crate::draw::model::{
    CasterVertices, Look, ModelPart, ModelPass, ModelPipelines, Source, Surfaces, Vertices,
};

pub(crate) const COST_PASS: &str = "skinned draw";
const DEFORM: &str = include_str!("deform.wgsl");
const COMPUTE: &str = include_str!("compute.wgsl");
const FORWARD: &str = include_str!("forward.wgsl");
const PRESKINNED_FORWARD: &str = include_str!("preskinned_forward.wgsl");
const SHADOW: &str = include_str!("shadow.wgsl");
const PRESKINNED_SHADOW: &str = include_str!("preskinned_shadow.wgsl");

struct ComputeSkin {
    layout: wgpu::BindGroupLayout,
    pipeline: thrum_render::runtime::ComputePipeline,
}

impl ComputeSkin {
    fn new(device: &PipelineDevice) -> Self {
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("cooked skin compute"),
            entries: &[
                binding::storage(0, wgpu::ShaderStages::COMPUTE, true, 0),
                binding::storage(1, wgpu::ShaderStages::COMPUTE, true, 0),
                binding::storage(2, wgpu::ShaderStages::COMPUTE, false, 0),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("cooked skin compute"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("cooked skin compute"),
            source: wgpu::ShaderSource::Wgsl(format!("{DEFORM}\n{COMPUTE}").into()),
        });
        let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
            label: Some("cooked skin compute"),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("skin_compute"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        Self {
            layout: layout.into_raw(),
            pipeline,
        }
    }
}

pub(crate) struct Pipelines {
    selection: SkinningSelection,
    compute: Option<ComputeSkin>,
    far: Option<Far>,
    near: Passes,
}

struct Far {
    render: Box<Passes>,
    selector: far::Selector,
}

/// The draws for one vertex path, with no compute or tier selection state.
struct Passes {
    layout: wgpu::BindGroupLayout,
    main: thrum_render::runtime::RenderPipeline,
    dry: Option<thrum_render::runtime::RenderPipeline>,
    receiver: Option<thrum_render::runtime::RenderPipeline>,
    secondary: Vec<thrum_render::runtime::RenderPipeline>,
    shadow: CasterTargets<thrum_render::runtime::RenderPipeline>,
    secondary_shadow: Vec<Option<thrum_render::runtime::RenderPipeline>>,
    /// Built only when the configuration places a skin that wears its own materials.
    models: Option<Box<ModelPipelines>>,
}

/// What draws the skins of one pass: a pipeline for the textures a caller named, and one for
/// each finish of a model's own materials.
#[derive(Clone, Copy)]
struct SkinPass<'a> {
    named: &'a thrum_render::runtime::RenderPipeline,
    model: Option<ModelPass<'a>>,
}

impl Pipelines {
    pub(crate) fn new(
        surface: &SceneSurface<'_>,
        targets: &crate::material::Target,
        placements: &[SkinnedPlacement],
        selection: SkinningSelection,
    ) -> Self {
        let tiers = placements.iter().any(|placement| placement.tiers);
        let translucent = placements
            .iter()
            .any(|placement| placement.geometry.transmission > 0.0);
        let models = placements
            .iter()
            .any(|placement| placement.geometry.own_materials);
        let scene = SkinnedScene {
            surface,
            targets,
            translucent,
            models,
        };
        let preskinned = selection.path == SkinningPath::ComputeOnce;
        let near = Passes::build(&scene, false, preskinned);
        let compute = preskinned.then(|| ComputeSkin::new(surface.device));
        let far = tiers.then(|| Far {
            render: Box::new(Passes::build(&scene, true, false)),
            selector: far::Selector::new(surface.device, surface.downlevel),
        });
        Self {
            selection,
            compute,
            far,
            near,
        }
    }

    pub(crate) const fn selection(&self) -> SkinningSelection {
        self.selection
    }

    pub(crate) const fn uses_compute_skinning(&self) -> bool {
        self.compute.is_some()
    }

    pub(crate) fn skin_compute(
        &self,
        instances: &[Instance],
        pass: &mut wgpu::ComputePass<'_>,
    ) -> usize {
        let Some(compute) = &self.compute else {
            return 0;
        };
        let mut selected = instances
            .iter()
            .filter(|instance| instance.needs_compute_skin())
            .peekable();
        if selected.peek().is_none() {
            return 0;
        }
        pass.set_pipeline(&compute.pipeline);
        let mut dispatched = 0;
        for instance in selected {
            if let Some(group) = &instance.compute_group {
                let workgroups = instance
                    .resident
                    .vertex_count
                    .div_ceil(COMPUTE_WORKGROUP_SIZE);
                if workgroups > 0 {
                    pass.set_bind_group(0, group, &[]);
                    pass.dispatch_workgroups(workgroups, 1, 1);
                    dispatched += 1;
                }
            }
        }
        dispatched
    }
}

impl Passes {
    fn build(scene: &SkinnedScene<'_>, textured: bool, preskinned: bool) -> Self {
        let &SkinnedScene {
            surface,
            targets,
            translucent,
            models,
        } = scene;
        let device = surface.device;
        let mut entries = vec![binding::storage(4, wgpu::ShaderStages::VERTEX, true, 0)];
        if textured {
            entries.push(binding::texture(
                5,
                wgpu::ShaderStages::VERTEX,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D2,
            ));
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(super::DRAW_LABEL),
            entries: &entries,
        });
        let groups = [
            Some(surface.view_layout),
            Some(surface.light_layout),
            Some(surface.material_layout),
            Some(&layout),
        ];
        let main_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(super::DRAW_LABEL),
            bind_group_layouts: &groups,
            immediate_size: 0,
        });
        let main_source = surface
            .shader_config
            .with_transmission(translucent)
            .source();
        // Use the entry from each original scene shader. A rigid placement may
        // select the detail variant on the shared attachment target.
        let main = forward(
            textured,
            preskinned,
            device,
            &main_layout,
            &targets.main,
            &main_source,
            surface.fragment_entry,
        );
        let dry_source = surface.dry_shader_source.map(|_| {
            surface
                .shader_config
                .without_field()
                .with_transmission(translucent)
                .source()
        });
        let dry = dry_source.as_ref().map(|dry_source| {
            forward(
                textured,
                preskinned,
                device,
                &main_layout,
                &targets.main,
                dry_source,
                surface.fragment_entry,
            )
        });
        let receiver = targets.receiver.as_ref().map(|target| {
            forward(
                textured,
                preskinned,
                device,
                &main_layout,
                target,
                &main_source,
                target.fragment_entry,
            )
        });
        let mut secondary_surfaces = Vec::new();
        let secondary = surface
            .secondary_surfaces
            .iter()
            .zip(&targets.secondary)
            .map(|(view, target)| {
                let sec_source = view.shader_config.with_transmission(translucent).source();
                let pipeline_layout =
                    device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                        label: Some(super::DRAW_LABEL),
                        bind_group_layouts: &[
                            Some(view.view_layout),
                            Some(view.light_layout),
                            Some(view.material_layout),
                            Some(&layout),
                        ],
                        immediate_size: 0,
                    });
                let pipeline = forward(
                    textured,
                    preskinned,
                    device,
                    &pipeline_layout,
                    target,
                    &sec_source,
                    view.fragment_entry,
                );
                secondary_surfaces.push((sec_source, target.with_layout(pipeline_layout)));
                pipeline
            })
            .collect();
        let shadow = CasterTargets::new(surface, |view| {
            caster(device, &layout, view, textured, preskinned)
        });
        let secondary_shadow = surface
            .secondary_surfaces
            .iter()
            .map(|view| {
                view.shadow
                    .as_ref()
                    .map(|view| caster(device, &layout, view, textured, preskinned))
            })
            .collect();
        let models = models.then(|| {
            let main = targets.main.with_layout(main_layout.clone());
            let receiver = targets
                .receiver
                .as_ref()
                .map(|receiver| receiver.with_layout(main_layout.clone()));
            ModelPipelines::new(
                device,
                &Surfaces {
                    main: Source {
                        text: &main_source,
                        surface: &main,
                        fragment: surface.fragment_entry,
                    },
                    dry: dry_source.as_deref(),
                    receiver: receiver.as_ref(),
                    secondary: surface
                        .secondary_surfaces
                        .iter()
                        .zip(&secondary_surfaces)
                        .map(|(view, (text, surface))| Source {
                            text,
                            surface,
                            fragment: view.fragment_entry,
                        })
                        .collect(),
                    scene: surface,
                    secondary_shadows: surface
                        .secondary_surfaces
                        .iter()
                        .map(|view| view.shadow.as_ref())
                        .collect(),
                    material: surface.material_layout,
                },
                &Vertices {
                    source: &vertex_source(textured, preskinned),
                    entry: "skin_forward",
                    buffers: vec![Some(vertex_buffer(preskinned))],
                },
                &CasterVertices {
                    source: format!(
                        "{}\n{}",
                        caster_source(textured, preskinned),
                        masked_caster_source(textured, preskinned)
                    ),
                    entry: "masked_vertex",
                    buffers: vec![Some(vertex_buffer(preskinned))],
                    palette: Some(layout.clone()),
                },
            )
        });
        Self {
            layout: layout.into_raw(),
            main,
            dry,
            receiver,
            secondary,
            shadow,
            secondary_shadow,
            models: models.map(Box::new),
        }
    }

    fn camera(&self, dry: bool) -> SkinPass<'_> {
        SkinPass {
            named: self.dry.as_ref().filter(|_| dry).unwrap_or(&self.main),
            model: self.models.as_ref().map(|models| models.forward(dry)),
        }
    }

    fn ambient_receiver(&self) -> Option<SkinPass<'_>> {
        Some(SkinPass {
            named: self.receiver.as_ref()?,
            model: self.models.as_deref().and_then(ModelPipelines::receiver),
        })
    }

    fn secondary_camera(&self, index: usize) -> Option<SkinPass<'_>> {
        Some(SkinPass {
            named: self.secondary.get(index)?,
            model: self
                .models
                .as_ref()
                .and_then(|models| models.secondary(index)),
        })
    }

    /// The pass `cascade` of the main scene, or of secondary view `index`.
    fn casters(
        &self,
        index: Option<usize>,
        cascade: Option<&SecondaryShadowCascade>,
    ) -> Option<SkinPass<'_>> {
        let named = match index {
            None => self.shadow.get(cascade),
            Some(index) => self.secondary_shadow.get(index).and_then(Option::as_ref),
        }?;
        Some(SkinPass {
            named,
            model: self
                .models
                .as_ref()
                .map(|models| models.caster(index, cascade, named)),
        })
    }
}

impl Pipelines {
    pub(crate) fn bind_far(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &mut [Instance],
    ) {
        let Some(far) = &self.far else { return };
        let mut groups: Vec<Vec<usize>> = Vec::new();
        for (i, item) in instances.iter().enumerate() {
            if !item.placement.tiers
                || item
                    .resident
                    .locomotion
                    .as_ref()
                    .and_then(|r| r.set().pose_texture())
                    .is_none()
            {
                continue;
            }
            let g = &item.placement.geometry;
            if let Some(group) = groups.iter_mut().find(|group| {
                let other = &instances[group[0]];
                let h = &other.placement.geometry;
                Arc::ptr_eq(&item.resident, &other.resident)
                    && g.own_materials == h.own_materials
                    && g.texture == h.texture
                    && g.detail_normal == h.detail_normal
                    && g.occlusion_texture == h.occlusion_texture
                    && g.occlusion.to_bits() == h.occlusion.to_bits()
                    && g.transmission.to_bits() == h.transmission.to_bits()
                    && g.transmission_colour.map(f32::to_bits)
                        == h.transmission_colour.map(f32::to_bits)
                    && g.material == h.material
            }) {
                group.push(i);
            } else {
                groups.push(vec![i]);
            }
        }
        for members in groups {
            let first = members[0];

            let skin = &instances[first];
            let batch = far::Batch::new(
                device,
                queue,
                &far.selector,
                members,
                &skin.resident,
                &skin.look,
            );
            instances[first].batch = Some(RefCell::new(batch));
        }
    }

    pub(crate) fn stage_far(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        instances: &[Instance],
        frame: &ContributionFrame,
        views: &[SecondaryViewFrame],
        stats: &mut AnimationStats,
    ) {
        if let Some(far) = &self.far {
            let stage = far::Stage {
                device,
                queue,
                selector: &far.selector,
                layout: &far.render.layout,
                frame,
                views,
            };
            let member = |index: usize| {
                let skin = &instances[index];
                far::Member {
                    record: skin.far.get(),
                    requests: &skin.requests,
                }
            };
            for instance in instances {
                if let Some(batch) = &instance.batch {
                    batch.borrow_mut().stage(
                        &stage,
                        instance.resident.product.radius(),
                        member,
                        stats,
                    );
                }
            }
        }
    }

    pub(crate) fn select_far(&self, instances: &[Instance], pass: &mut wgpu::ComputePass<'_>) {
        if let Some(far) = &self.far {
            far.selector
                .select(instances.iter().filter_map(|i| i.batch.as_ref()), pass);
        }
    }

    fn draw_far(
        &self,
        instances: &[Instance],
        pass: &mut wgpu::RenderPass<'_>,
        view: far::View,
        drawer: impl FnOnce(&Passes) -> Option<SkinPass<'_>>,
    ) -> usize {
        let Some(drawer) = self.far.as_ref().and_then(|far| drawer(&far.render)) else {
            return 0;
        };
        let mut draws = 0;
        for instance in instances {
            let Some(batch) = &instance.batch else {
                continue;
            };
            let batch = batch.borrow();
            let Some(active) = batch.active(view) else {
                continue;
            };
            let camera = matches!(view, far::View::Camera(_));
            active.bind(pass, if camera { 3 } else { 1 });
            let own = instance.look.model().is_some();
            pass.set_vertex_buffer(0, instance.resident.vertices_for(own).slice(..));
            pass.set_index_buffer(
                instance.resident.indices.slice(..),
                wgpu::IndexFormat::Uint32,
            );
            let draw = |pass: &mut wgpu::RenderPass<'_>, index: usize| active.draw(pass, index);
            match &instance.look {
                Look::Named(material) => {
                    pass.set_pipeline(drawer.named);
                    if camera {
                        pass.set_bind_group(2, material, &[]);
                    }
                    draw(pass, 0);
                }
                Look::Model(parts) => {
                    if let Some(model) = drawer.model {
                        model.draw_apart(parts, pass, draw);
                    }
                }
            }
            draws += 1;
        }
        draws
    }
    /// Compile what `parts` need now, at the frame boundary that binds them.
    pub(crate) fn prepare_models(&self, site: &PipelineDevice, parts: &[ModelPart], tiers: bool) {
        let far = self.far.as_ref().filter(|_| tiers);
        for pipelines in std::iter::once(&self.near).chain(far.map(|far| &*far.render)) {
            if let Some(models) = &pipelines.models {
                models.prepare(site, parts);
            }
        }
    }

    pub(crate) fn draw(
        &self,
        instances: &[Instance],
        pass: &mut wgpu::RenderPass<'_>,
        dry: bool,
    ) -> usize {
        let near = Self::draw_colour(self.near.camera(dry), instances, pass, None);
        let _ = self.draw_far(instances, pass, far::View::Camera(None), |p| {
            Some(p.camera(dry))
        });
        near
    }

    pub(crate) fn draw_receiver(&self, instances: &[Instance], pass: &mut wgpu::RenderPass<'_>) {
        if let Some(view) = self.near.ambient_receiver() {
            let _ = Self::draw_colour(view, instances, pass, None);
            let _ = self.draw_far(
                instances,
                pass,
                far::View::Camera(None),
                Passes::ambient_receiver,
            );
        }
    }

    pub(crate) fn draw_secondary(
        &self,
        instances: &[Instance],
        pass: &mut wgpu::RenderPass<'_>,
        index: usize,
    ) -> usize {
        if let Some(view) = self.near.secondary_camera(index) {
            let near = Self::draw_colour(view, instances, pass, Some(index));
            let _ = self.draw_far(instances, pass, far::View::Camera(Some(index)), |p| {
                p.secondary_camera(index)
            });
            near
        } else {
            0
        }
    }

    fn draw_colour(
        view: SkinPass<'_>,
        instances: &[Instance],
        pass: &mut wgpu::RenderPass<'_>,
        index: Option<usize>,
    ) -> usize {
        view.draw(instances, pass, 3, |instance| {
            let visible = instance.visible.get();
            index.map_or(visible.main, |i| visible.in_view(i))
        })
    }

    pub(crate) fn draw_shadow(
        &self,
        instances: &[Instance],
        pass: &mut wgpu::RenderPass<'_>,
        secondary: Option<usize>,
        cascade: Option<&SecondaryShadowCascade>,
    ) -> usize {
        let key = cascade.map_or(SunLayerKey::Height, |c| c.key);
        let far = self.draw_far(instances, pass, far::View::Sun(key), |p| {
            p.casters(secondary, cascade)
        });
        let Some(view) = self.near.casters(secondary, cascade) else {
            return 0;
        };
        far + view.draw(instances, pass, 1, |instance| {
            instance.caster.get().is_some_and(|bounds| {
                cascade.is_none_or(|view| {
                    view.overlaps(bounds)
                        && (!instance.placement.tiers || instance.requests.borrow().casts(view.key))
                })
            })
        })
    }
}

impl SkinPass<'_> {
    /// Draw the near instances `admits`, binding their palettes at `palette_group`. A Sun pass
    /// binds them at 1, and a camera at 3 with the material at 2.
    fn draw(
        self,
        instances: &[Instance],
        pass: &mut wgpu::RenderPass<'_>,
        palette_group: u32,
        admits: impl Fn(&Instance) -> bool,
    ) -> usize {
        let near = |instance: &&Instance| instance.far.get().is_none() && admits(instance);
        let mut count = 0;
        for instance in instances.iter().filter(near) {
            let Some(material) = instance.look.named() else {
                continue;
            };
            if count == 0 {
                pass.set_pipeline(self.named);
            }
            if palette_group == 3 {
                pass.set_bind_group(2, material, &[]);
            }
            instance.bind_draw(pass, palette_group);
            pass.draw_indexed(0..instance.resident.count, 0, 0..1);
            count += 1;
        }
        let Some(model) = self.model else {
            return count;
        };
        for instance in instances.iter().filter(near) {
            let Some(parts) = instance.look.model() else {
                continue;
            };
            instance.bind_draw(pass, palette_group);
            model.draw(parts, pass, |pass, piece| {
                pass.draw_indexed(piece.indices.clone(), 0, 0..1);
            });
            count += 1;
        }
        count
    }
}

/// What every skin pipeline of a scene is built from.
struct SkinnedScene<'a> {
    surface: &'a SceneSurface<'a>,
    targets: &'a crate::material::Target,
    translucent: bool,
    models: bool,
}

const VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 5] = wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint32x4, 4 => Float32x4];
const DEFORMED_VERTEX_ATTRIBUTES: [wgpu::VertexAttribute; 4] =
    wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x2];
const DEFORMED_SHADOW_ATTRIBUTES: [wgpu::VertexAttribute; 1] =
    wgpu::vertex_attr_array![0 => Float32x3];

fn vertex_layout() -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: size_of::<SkinVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &VERTEX_ATTRIBUTES,
    }
}

fn deformed_vertex_layout(shadow: bool) -> wgpu::VertexBufferLayout<'static> {
    wgpu::VertexBufferLayout {
        array_stride: size_of::<DeformedVertex>() as u64,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: if shadow {
            &DEFORMED_SHADOW_ATTRIBUTES
        } else {
            &DEFORMED_VERTEX_ATTRIBUTES
        },
    }
}

/// The deformed vertex and texture coordinates a shaded pass or masked caster reads.
fn vertex_buffer(preskinned: bool) -> wgpu::VertexBufferLayout<'static> {
    if preskinned {
        deformed_vertex_layout(false)
    } else {
        vertex_layout()
    }
}

/// The skinned vertex entry that follows a scene source.
pub(crate) fn vertex_source(textured: bool, preskinned: bool) -> String {
    let forward = if textured {
        far::shader(false)
    } else if preskinned {
        PRESKINNED_FORWARD.to_owned()
    } else {
        FORWARD.to_owned()
    };
    format!("{}\n{DEFORM}\n{forward}", crate::records::COOKED_SHADER)
}

pub(crate) fn caster_source(textured: bool, preskinned: bool) -> String {
    let shadow = if textured {
        far::shader(true)
    } else if preskinned {
        PRESKINNED_SHADOW.to_owned()
    } else {
        SHADOW.to_owned()
    };
    format!("{DEFORM}\n{shadow}")
}

/// The vertex entry of a masked model's caster, after [`caster_source`].
pub(crate) fn masked_caster_source(textured: bool, preskinned: bool) -> &'static str {
    if textured {
        include_str!("far_masked_shadow.wgsl")
    } else if preskinned {
        include_str!("preskinned_masked_shadow.wgsl")
    } else {
        include_str!("masked_shadow.wgsl")
    }
}

fn forward(
    textured: bool,
    preskinned: bool,
    device: &PipelineDevice,
    layout: &wgpu::PipelineLayout,
    target: &crate::material::surface::MeshSurface,
    source: &str,
    fragment_entry: &str,
) -> thrum_render::runtime::RenderPipeline {
    let source = format!("{source}\n{}", vertex_source(textured, preskinned));
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(super::DRAW_LABEL),
        source: wgpu::ShaderSource::Wgsl(source.into()),
    });
    let buffer_layout = vertex_buffer(preskinned);
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(super::DRAW_LABEL),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("skin_forward"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(buffer_layout)],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: Some(target.depth()),
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some(fragment_entry),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &target.color_formats,
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn caster(
    device: &PipelineDevice,
    palette: &wgpu::BindGroupLayout,
    surface: &SceneShadowSurface<'_>,
    textured: bool,
    preskinned: bool,
) -> thrum_render::runtime::RenderPipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(super::DRAW_LABEL),
        bind_group_layouts: &[Some(surface.view_layout), Some(palette)],
        immediate_size: 0,
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(super::DRAW_LABEL),
        source: wgpu::ShaderSource::Wgsl(caster_source(textured, preskinned).into()),
    });
    let buffer_layout = if preskinned {
        deformed_vertex_layout(true)
    } else {
        vertex_layout()
    };
    device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(super::DRAW_LABEL),
        layout: Some(&layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("skin_caster"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            buffers: &[Some(buffer_layout)],
        },
        primitive: crate::draw::shadow::caster_primitive(surface),
        depth_stencil: Some(crate::draw::shadow::caster_depth(surface)),
        multisample: wgpu::MultisampleState::default(),
        fragment: None,
        multiview_mask: None,
        cache: None,
    })
}

pub(crate) struct Instance {
    resident: Arc<Resident>,
    placement: SkinnedPlacement,
    base_model: Mat4,
    look: Look,
    storage: wgpu::Buffer,
    group: wgpu::BindGroup,
    deformed: Option<wgpu::Buffer>,
    compute_group: Option<wgpu::BindGroup>,
    poses: RefCell<Poses>,
    batch: Option<RefCell<far::Batch>>,
    far: Cell<Option<crate::records::FarRecord>>,
    requests: RefCell<requests::Requests>,
    shadow_only: Cell<Option<Tier>>,
    submitted_shadow_only: Cell<Option<Tier>>,
    visible: Cell<Visible>,
    caster: Cell<Option<ShadowBounds>>,
    cast: RefCell<casts::Cast>,
}

impl Instance {
    pub(crate) fn new(
        device: &wgpu::Device,
        pipelines: &Pipelines,
        resident: Arc<Resident>,
        placement: SkinnedPlacement,
        look: Look,
    ) -> Self {
        let size = size_of::<Header>()
            + resident.product.skeleton().joints().len() * size_of::<PaletteJoint>();
        let storage = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(super::DRAW_LABEL),
            size: size as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(super::DRAW_LABEL),
            layout: &pipelines.near.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 4,
                resource: storage.as_entire_binding(),
            }],
        });
        let (deformed, compute_group) = if let Some(compute) = &pipelines.compute {
            let deformed_size =
                (u64::from(resident.vertex_count) * size_of::<DeformedVertex>() as u64).max(4);
            let deformed = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("cooked skin deformed vertices"),
                size: deformed_size,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::VERTEX,
                mapped_at_creation: false,
            });
            let compute_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("cooked skin compute"),
                layout: &compute.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: resident
                            .vertices_for(look.model().is_some())
                            .as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: storage.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: deformed.as_entire_binding(),
                    },
                ],
            });
            (Some(deformed), Some(compute_group))
        } else {
            (None, None)
        };
        let mut base_model = Mat4::from_cols_array_2d(&placement.geometry.transform);
        if placement.geometry.rest_on_ground {
            let low = resident
                .product
                .skin()
                .vertices()
                .iter()
                .map(|v| base_model.transform_vector3(Vec3::from(v.position)).y)
                .fold(f32::INFINITY, f32::min);
            base_model.w_axis.y -= low;
        }
        Self {
            resident,
            placement,
            base_model,
            look,
            storage,
            group,
            deformed,
            compute_group,
            poses: RefCell::default(),
            batch: None,
            far: Cell::default(),
            requests: RefCell::default(),
            shadow_only: Cell::default(),
            submitted_shadow_only: Cell::default(),
            visible: Cell::default(),
            caster: Cell::default(),
            cast: RefCell::default(),
        }
    }

    pub(crate) fn caster_bounds(&self) -> Option<ShadowBounds> {
        self.caster.get()
    }

    /// This placement was posed from the distant rows this picture.
    pub(crate) fn sampled_far(&self) -> bool {
        self.far.get().is_some()
    }

    /// This placement owns a selection batch for the distant rows, including other placements.
    pub(crate) fn selects_far(&self) -> bool {
        self.batch
            .as_ref()
            .is_some_and(|batch| batch.borrow().has_active_lists())
    }

    pub(crate) fn needs_compute_skin(&self) -> bool {
        if self.compute_group.is_none() || self.far.get().is_some() {
            return false;
        }
        let visible = self.visible.get();
        visible.main || visible.secondary != 0 || self.caster.get().is_some()
    }

    fn bind_draw(&self, pass: &mut wgpu::RenderPass<'_>, palette_group: u32) {
        pass.set_bind_group(palette_group, &self.group, &[]);
        let vertices = match &self.deformed {
            Some(deformed) => deformed,
            None => self.resident.vertices_for(self.look.model().is_some()),
        };
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_index_buffer(self.resident.indices.slice(..), wgpu::IndexFormat::Uint32);
    }

    fn admit(
        &self,
        tick: u64,
        frame: &ContributionFrame,
        views: &[SecondaryViewFrame],
        shadows: bool,
        model: Mat4,
        reaches: bool,
        stats: &mut AnimationStats,
    ) -> Option<Tier> {
        let product = &self.resident.product;
        let reach_margin = if reaches || self.placement.locomoted.is_some() {
            thrum_asset::animation::MAX_REACH_CORRECTION + thrum_asset::animation::MAX_BODY_DROP
        } else {
            0.0
        };
        let r = (product.radius() + reach_margin) * model.x_axis.truncate().length();
        let centre = model.w_axis.truncate();
        let visible = Visible::select(frame, views, centre, r);
        let caster = (shadows && self.placement.geometry.casts_shadows)
            .then(|| ShadowBounds::new((centre - r).into(), (centre + r).into()))
            .flatten()
            .filter(|&bounds| {
                visible.main
                    || frame
                        .sun_casters
                        .is_some_and(|volume| volume.overlaps(bounds))
                    || views.iter().any(|view| {
                        view.sun_casters
                            .is_some_and(|volume| volume.overlaps(bounds))
                    })
            });
        let (tier, caster) = if self.placement.tiers {
            let mut requests = self.requests.borrow_mut();
            let tier = requests.select(tick, frame, views, visible, centre, r, caster);
            (tier, caster.filter(|_| requests.has_shadow()))
        } else {
            (Tier::Near, caster)
        };
        if !visible.main && visible.secondary == 0 && caster.is_none() {
            return None;
        }
        if !visible.main
            && visible.secondary == 0
            && let Some(source) = &self.placement.locomoted
        {
            self.shadow_only.set(Some(tier));
            if let Some(old) = self.submitted_shadow_only.get()
                && old != tier
            {
                stats
                    .shadow_tier_change
                    .get_or_insert((source.entity, old, tier));
            }
        }
        self.visible.set(visible);
        self.caster.set(caster);
        stats.instances += 1;
        stats.main_instances += usize::from(visible.main);
        stats.secondary_instances += usize::from(visible.secondary != 0);
        stats.secondary_only_instances +=
            usize::from(!visible.main && visible.secondary != 0 && caster.is_none());
        stats.joints += product.skeleton().joints().len();
        Some(tier)
    }

    pub(crate) fn sample(
        &self,
        queue: &wgpu::Queue,
        frame: &ContributionFrame,
        views: &[SecondaryViewFrame],
        shadows: bool,
        stats: &mut AnimationStats,
    ) {
        self.shadow_only.set(None);
        self.far.set(None);
        self.visible.set(Visible::default());
        self.caster.set(None);
        let product = &self.resident.product;
        let locomotion = self
            .placement
            .locomoted
            .as_ref()
            .zip(self.resident.locomotion.as_ref());
        let sample = match locomotion {
            Some((locomoted, _)) => {
                let (tick, alpha) = presented(locomoted, frame);
                let read = |t: u64| (locomoted.committed)(t.max(locomoted.start));
                let shown = read(tick).lerp(read(tick + 1), alpha);
                AnimationSample {
                    translation: shown.position.into(),
                    rotation: shown.rotation().to_array(),
                    ..AnimationSample::default()
                }
            }
            None => self.placement.sample(frame.time, product.clip().duration()),
        };
        let delta = Vec3::from(sample.translation);
        let rot = Quat::from_array(sample.rotation);
        if !sample.active
            || !delta.is_finite()
            || !rot.is_finite()
            || rot.length_squared() < 1e-6
            || !sample.clip_seconds.is_finite()
            || !sample.blend.is_finite()
            || sample
                .blend_from
                .is_some_and(|from| !from.seconds.is_finite())
        {
            return;
        }
        let model = sample.model(self.base_model);
        let reaches = sample.reach.iter().any(Option::is_some);
        let tick = locomotion.map_or(frame.time.tick, |(locomoted, _)| {
            presented(locomoted, frame).0
        });
        let Some(tier) = self.admit(
            tick,
            frame,
            views,
            shadows && sample.casts_shadows,
            model,
            reaches,
            stats,
        ) else {
            return;
        };
        let visible = self.visible.get();
        let centre = model.w_axis.truncate();
        if let Some((source, rig)) = locomotion {
            if tier == Tier::Far && rig.set().pose_texture().is_some() {
                self.far.set(Some(self.poses.borrow_mut().record(
                    self.base_model,
                    source,
                    rig,
                    model,
                    frame,
                )));
                stats.far_instances += 1;
                return;
            }
            if tier == Tier::Near {
                stats.near_instances += 1;
            } else {
                stats.mid_instances += 1;
            }
        }
        let distance = centre.distance(Vec3::from(frame.camera));
        let far = distance > self.placement.far_distance;
        self.poses.borrow_mut().sample(
            &poses::Admitted {
                frame,
                product,
                sample: &sample,
                locomotion,
                model,
                base_model: self.base_model,
                tier,
                reaches,
                far,
                may_continue: visible.main && !frame.history_reset,
            },
            queue,
            &self.storage,
            stats,
        );
    }

    /// Whether this picture casts it into the main view's cascades.
    fn casts_near(&self) -> bool {
        !self.placement.tiers
            || self
                .requests
                .borrow()
                .casts_any(|key| matches!(key, SunLayerKey::Cascade { slot: None, .. }))
    }

    fn current_cast(&self) -> casts::Current<'_> {
        let bounds = self.caster.get();
        casts::Current {
            bounds,
            near: bounds.is_some() && self.casts_near(),
            far: self.far.get(),
            poses: &self.poses,
        }
    }

    pub(crate) fn caster_changes(&self, changes: &mut CasterChanges) {
        self.cast
            .borrow()
            .changes(&self.current_cast(), &self.resident, changes);
    }

    pub(crate) fn submitted(&self, advanced: bool) {
        self.submitted_shadow_only.set(self.shadow_only.get());
        self.cast.borrow_mut().commit(&self.current_cast());
        self.requests.borrow_mut().submitted(advanced);
        if advanced {
            self.poses
                .borrow_mut()
                .submitted(self.visible.get().main && self.far.get().is_none());
        }
    }
}

#[cfg(test)]
mod tests;
