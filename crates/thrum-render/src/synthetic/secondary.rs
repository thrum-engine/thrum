//! Secondary opaque draws share the scene's world data and shading. Slot
//! preparation is separate from asking, and an idle slot begins no GPU pass.

use super::{
    mesh_route::BucketRoute,
    recording::PassRecording,
    shadow::ShadowPrepared,
    view::{AUX_BYTES, SyntheticView, VIEW_BYTES},
};
use crate::binding;
use crate::error::RenderError;
use crate::features::shadow::layers::SunLayers;
use crate::features::shadow::sun::SunCasterVolume;
use crate::graph::PassBody;
use crate::lighting::lamps::SyntheticPointLight;
use crate::pass_key::{PassKey, PipelineRole, SecondaryStage};
use crate::render_config::{DEPTH_FORMAT, SCENE_FORMAT};
use crate::visibility::secondary::SecondaryVisibility;
use crate::{
    features::views::{
        SecondarySceneSurface, SecondaryView, SecondaryViewError, SecondaryViewFrame,
        SecondaryViewRecord, SecondaryViewRequest, SecondaryViewSlot, ViewAir,
    },
    graph::{
        Access, AccessKind, CompiledPass, FrameGraph, GraphColorAttachment, GraphDepthAttachment,
        PassScope, PipelineKey, ResourceDescriptor, ResourceId, ResourceScope,
    },
};
use std::{collections::BTreeSet, sync::Arc};

/// One name template, used by the graph, timing and observers.
pub(super) const PASS: &str = "secondary view opaque";
const RECORD_BYTES: u64 = size_of::<SecondaryViewRecord>() as u64;
pub(super) mod lighting;
pub(super) mod sun;

/// Both pipelines see the clipped view and the mapped light group. The resolve
/// replaces the material group, so each layout has its own stage budget.
fn shader_inputs(
    view: &[wgpu::BindGroupLayoutEntry],
    lights: binding::StageBindings,
    view_sheet: bool,
    surfaces: bool,
) -> (binding::StageBindings, Option<binding::StageBindings>) {
    let stage = wgpu::ShaderStages::FRAGMENT;
    let shared = lights.including([view], stage);
    let materials = binding::scene_material_entries();
    let sheet = view_sheet.then(super::monitor_sheet::Sheet::entry);
    let opaque = shared.including([materials.as_slice(), sheet.as_slice()], stage);
    let resolve =
        surfaces.then(|| shared.including([super::surfaces::lighting_entries().as_slice()], stage));
    (opaque, resolve)
}

fn admit_fragment(
    counts: binding::StageBindings,
    limits: &wgpu::Limits,
) -> Result<(), SecondaryViewError> {
    if counts.uniform_buffers > limits.max_uniform_buffers_per_shader_stage {
        return Err(SecondaryViewError::RecordLimit);
    }
    if !counts.fits(limits) {
        return Err(SecondaryViewError::ShaderLimit);
    }
    Ok(())
}

pub(super) use crate::pass_key::SecondaryStage as Stage;

impl Stage {
    pub(super) fn kind(self) -> crate::graph::PassKind {
        match self {
            Self::Opaque | Self::Surfaces | Self::Sun(_) => crate::graph::PassKind::Render,
            Self::Clusters | Self::Aerial | Self::Visibility | Self::Casters => {
                crate::graph::PassKind::Compute
            }
        }
    }
}

/// Immutable handles and their prepared slots always move together.
/// Resizing replaces the targets while retaining the current light sources.
#[derive(Default)]
pub(crate) struct SecondarySet {
    prepared: Vec<SecondaryPrepared>,
    handles: Vec<SecondaryView>,
    sources: Vec<SyntheticPointLight>,
}

impl SecondarySet {
    pub(super) fn new(prepared: Vec<SecondaryPrepared>, sources: &[SyntheticPointLight]) -> Self {
        Self {
            handles: prepared.iter().map(|slot| slot.handle.clone()).collect(),
            sources: if prepared.is_empty() {
                Vec::new()
            } else {
                sources.to_vec()
            },
            prepared,
        }
    }

    pub(super) fn slots(&self) -> &[SecondaryPrepared] {
        &self.prepared
    }

    pub(super) fn update_sources(&mut self, sources: &[SyntheticPointLight]) {
        if !self.prepared.is_empty() {
            sources.clone_into(&mut self.sources);
        }
    }

    pub(super) fn sources(&self) -> &[SyntheticPointLight] {
        &self.sources
    }

    pub(super) fn set_caster_member_counts(&mut self, counts: crate::visibility::MemberCounts) {
        for slot in &mut self.prepared {
            slot.set_caster_member_counts(counts);
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn replace_targets(&mut self, targets: Self) {
        self.prepared = targets.prepared;
        self.handles = targets.handles;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(super) fn resized(
        slots: &mut [SecondaryPrepared],
        extents: &[[u32; 2]],
        device: &wgpu::Device,
        camera: [f32; 3],
    ) -> Self {
        assert_eq!(slots.len(), extents.len());
        for (slot, &extent) in slots.iter_mut().zip(extents) {
            if slot.handle.maximum_extent() != extent {
                slot.handle = slot.handle.resized(
                    &secondary_texture(device, extent, SCENE_FORMAT),
                    &secondary_texture(device, extent, DEPTH_FORMAT),
                    camera,
                );
            }
        }
        Self::new(slots.to_vec(), &[])
    }

    pub(crate) fn handles(&self) -> &[SecondaryView] {
        &self.handles
    }
}

/// Borrowed world bindings for a slot. The camera, compaction and lighting
/// choices are fixed here so recording never needs the primary scene.
pub(super) struct RasterInputs<'a> {
    pub(super) device: &'a crate::device::PipelineDevice,
    pub(super) queue: &'a wgpu::Queue,
    pub(super) camera: [f32; 3],
    pub(super) key: PipelineKey,
    pub(super) variant: crate::shaders::SceneVariant,
    pub(super) light_layout: &'a wgpu::BindGroupLayout,
    pub(super) surfaces: Option<&'a super::surfaces::Lighting>,
    pub(super) material_layout: &'a wgpu::BindGroupLayout,
    pub(super) instance_layout: wgpu::BindGroupLayout,
    pub(super) visibility: Option<&'a crate::visibility::VisibilityPrepared>,
    pub(super) route: Option<&'a BucketRoute>,
    pub(super) instances: &'a wgpu::Buffer,
    pub(super) serials: &'a wgpu::Buffer,
    pub(super) air_shadow: bool,
}

/// Created once for this scene's secondary views. A slot owns its camera,
/// attachments and light buffers. All slots clone the same pipeline handles.
#[derive(Clone)]
pub(super) struct Programs {
    layout: crate::device::PipelineInput<wgpu::BindGroupLayout>,
    resolve: Option<crate::device::RenderPipeline>,
    pipelines: [crate::device::RenderPipeline; 3],
    shader_config: crate::render_config::SceneShaderConfig,
    fragment_entry: &'static str,
    source: Arc<str>,
}

pub(super) fn view_entries(
    meshes: bool,
    mode: crate::capabilities::culling::CullMode,
    maps: bool,
    air_shadow: bool,
) -> Vec<wgpu::BindGroupLayoutEntry> {
    let mut entries = super::forward::bindings::view_entries(
        meshes,
        mode,
        maps.then_some(wgpu::ShaderStages::FRAGMENT),
        air_shadow,
    );
    entries.push(binding::uniform(
        6,
        wgpu::ShaderStages::FRAGMENT,
        RECORD_BYTES,
    ));
    if maps {
        let mut height = *entries
            .iter()
            .find(|entry| entry.binding == 3)
            .expect("shadow layout includes its map array");
        height.binding = 7;
        entries.push(height);
    }
    entries
}

impl Programs {
    pub(super) fn new(
        raster: &RasterInputs<'_>,
        maps: bool,
        lights: binding::StageBindings,
        limits: &wgpu::Limits,
    ) -> Result<Self, SecondaryViewError> {
        let device = raster.device;
        let variant = raster.variant;
        let shadowed = variant.shadows == crate::render_config::SunShadows::Enabled;
        let entries = view_entries(
            raster.route.is_some(),
            raster.visibility.map_or(
                crate::capabilities::culling::CullMode::Direct,
                crate::visibility::VisibilityPrepared::mode,
            ),
            maps,
            raster.air_shadow,
        );
        let (opaque, resolve) = shader_inputs(
            &entries,
            lights,
            variant.view_sheet,
            raster.surfaces.is_some(),
        );
        admit_fragment(opaque, limits)?;
        if let Some(inputs) = resolve {
            admit_fragment(inputs, limits)?;
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(PASS),
            entries: &entries,
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(PASS),
            bind_group_layouts: &[
                Some(&layout),
                Some(raster.light_layout),
                Some(raster.material_layout),
                Some(&raster.instance_layout),
            ],
            immediate_size: 0,
        });
        let (source, shader) = crate::features::programs::Shader::SecondaryScene(variant)
            .compile_with_source(device, PASS, false);
        let source = variant.contributed(crate::features::programs::Shader::SecondaryScene, source);
        let [vertex_entry, fragment_entry] = pass_entries(
            raster.route.is_some() || raster.visibility.is_some(),
            shadowed,
            variant.laid,
        );
        let pipelines = [
            super::buckets::PipelineClass::Ordinary,
            super::buckets::PipelineClass::Mirrored,
            super::buckets::PipelineClass::TwoSided,
        ]
        .map(|class| {
            device.render(&wgpu::RenderPipelineDescriptor {
                label: Some(PASS),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(vertex_entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    buffers: &[],
                },
                primitive: class.primitive(false),
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Greater),
                    stencil: wgpu::StencilState::default(),
                    bias: wgpu::DepthBiasState::default(),
                }),
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(fragment_entry),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: SCENE_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        });
        let resolve = raster.surfaces.map(|lighting| {
            lighting.secondary_pipeline(device, [&layout, raster.light_layout], &source, shadowed)
        });
        Ok(Self {
            layout,
            pipelines,
            resolve,
            shader_config: crate::render_config::SceneShaderConfig::for_draw(variant, true),
            fragment_entry: secondary_fragment(shadowed),
            source: source.into(),
        })
    }
}

#[derive(Clone)]
pub(super) struct SecondaryPrepared {
    handle: SecondaryView,
    queue: wgpu::Queue,
    view: wgpu::Buffer,
    aux: wgpu::Buffer,
    programs: Programs,
    key: PipelineKey,
    lighting: lighting::Lighting,
    aerial: Option<crate::atmosphere::SecondaryAerial>,
    sun: Option<sun::Sun>,
    culling: Option<(SecondaryVisibility, crate::visibility::VisibilityTarget)>,
}

pub(super) struct Resources {
    colour: ResourceId,
    depth: ResourceId,
    sun: Option<ResourceId>,
    pub(super) surfaces: Option<super::surfaces::Resources>,
}

/// All the bindings lent to one slot of a target, including the images
/// that its own opaque draw reads when a game supplies surface shaders.
pub(super) struct Target {
    pub(super) view: wgpu::BindGroup,
    pub(super) surfaces: Option<(wgpu::BindGroup, super::surfaces::Target)>,
}

fn secondary_texture(
    device: &wgpu::Device,
    extent: [u32; 2],
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some(PASS),
        size: wgpu::Extent3d {
            width: extent[0],
            height: extent[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    })
}

/// The vertex and the fragment entry that the scene's own draws take in a view beside the picture.
fn pass_entries(compacted: bool, shadowed: bool, laid: bool) -> [&'static str; 2] {
    let vertex = if compacted {
        "compacted_vertex"
    } else {
        "vertex"
    };
    [vertex, secondary_fragment(shadowed)].map(|plain| super::laid::entry(plain, laid))
}

fn secondary_fragment(shadowed: bool) -> &'static str {
    if shadowed {
        "secondary_shadowed_fragment"
    } else {
        "secondary_fragment"
    }
}

impl SecondaryPrepared {
    /// Pipeline key of one of this view's stages.
    fn stage_key(&self, index: usize, stage: Stage) -> PipelineKey {
        PipelineRole::Secondary {
            view: crate::pass_key::pass_index(index),
            stage,
        }
        .key(self.key)
    }

    pub(super) fn new(
        raster: &RasterInputs<'_>,
        programs: &Programs,
        index: u32,
        extent: [u32; 2],
        lighting: lighting::Lighting,
        aerial: Option<crate::atmosphere::SecondaryAerial>,
        sun: Option<sun::Sun>,
    ) -> Self {
        let device = raster.device;
        let queue = raster.queue;
        let buffer = |label, size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let colour = secondary_texture(device, extent, SCENE_FORMAT);
        let depth = secondary_texture(device, extent, DEPTH_FORMAT);
        let view = buffer("secondary raster view", VIEW_BYTES as u64);
        let handle = SecondaryView::new(
            &colour,
            &depth,
            buffer("secondary view record", RECORD_BYTES),
            raster.camera,
            raster.key.device_generation,
        );
        let culling = raster.visibility.map(|world| {
            (
                SecondaryVisibility::new(world, device, handle.record()),
                world.member_target(
                    device,
                    (&view, raster.instances, raster.serials),
                    raster.route.map(BucketRoute::member_inputs),
                ),
            )
        });
        Self {
            handle,
            queue: queue.clone(),
            view,
            aux: buffer("secondary raster auxiliary", AUX_BYTES as u64),
            programs: programs.clone(),
            key: PipelineRole::Secondary {
                view: index,
                stage: Stage::Opaque,
            }
            .key(raster.key),
            lighting,
            aerial,
            sun,
            culling,
        }
    }

    pub(super) fn target(
        &self,
        device: &wgpu::Device,
        main: &[wgpu::BindGroupEntry<'_>],
        route: Option<&super::mesh_route::TargetMembers>,
        maker: Option<(&wgpu::BindGroupLayout, &super::surfaces::Lighting)>,
        ids: &Resources,
        textures: &crate::graph::GraphTextures,
    ) -> Result<Target, RenderError> {
        let mut entries = main.to_vec();
        if let Some(sun) = &self.sun {
            let mut height = main
                .iter()
                .find(|entry| entry.binding == 3)
                .expect("main Sun maps")
                .clone();
            height.binding = 7;
            entries.push(height);
            for entry in &mut entries {
                match entry.binding {
                    2 => entry.resource = sun.prepared.sample_buffer.as_entire_binding(),
                    3 => {
                        entry.resource =
                            wgpu::BindingResource::TextureView(&sun.prepared.maps().array_view);
                    }
                    _ => (),
                }
            }
        }
        for entry in &mut entries {
            match entry.binding {
                0 => {
                    entry.resource = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.view,
                        offset: 0,
                        size: wgpu::BufferSize::new(VIEW_BYTES as u64),
                    });
                }
                1 => entry.resource = self.aux.as_entire_binding(),
                5 => {
                    if let Some((_, target)) = &self.culling {
                        let size = route.map(|route| route.segment_bytes);
                        entry.resource = wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                            buffer: target.visible(),
                            offset: 0,
                            size: size.and_then(wgpu::BufferSize::new),
                        });
                    } else if let Some(route) = route {
                        *entry = route.members_entry(5);
                    }
                }
                _ => (),
            }
        }
        // Makers use the same pipelines and group 0 as the main camera. Lend
        // this slot's view and auxiliary buffers, before its extra bindings.
        let surfaces = match (maker, &ids.surfaces) {
            (Some((layout, lighting)), Some(ids)) => {
                let view = device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("secondary surface camera"),
                    layout,
                    entries: &entries[..main.len()],
                });
                Some((view, lighting.target(device, textures, ids)?))
            }
            (None, None) => None,
            _ => return Err(RenderError::GraphPassMismatch),
        };
        entries.push(wgpu::BindGroupEntry {
            binding: 6,
            resource: self.handle.record().as_entire_binding(),
        });
        let view = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &self.programs.layout,
            entries: &entries,
        });
        Ok(Target { view, surfaces })
    }

    pub(super) fn light_surfaces(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        target: &Target,
    ) -> Result<(), RenderError> {
        let (Some(resolve), Some((_, surfaces))) = (&self.programs.resolve, &target.surfaces)
        else {
            return Err(RenderError::GraphPassMismatch);
        };
        pass.set_pipeline(resolve);
        surfaces.light(pass, false);
        Ok(())
    }

    pub(super) fn append(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        shared: &[Access],
        makers: Option<&super::surfaces::Draws<'_>>,
        index: usize,
        visibility: Option<&crate::visibility::VisibilityPrepared>,
    ) -> Result<(Resources, Vec<Access>), RenderError> {
        let imported = ResourceScope::Imported { initialized: true };
        let texture = |graph: &mut FrameGraph, texture: &wgpu::Texture| {
            graph.resource(ResourceDescriptor::of_texture(texture), imported)
        };
        let colour = texture(graph, self.handle.colour().texture())?;
        let depth = texture(graph, self.handle.depth().texture())?;
        let record = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: RECORD_BYTES,
                usage: self.handle.record().usage(),
            },
            imported,
        )?;
        let mut accesses = shared.to_vec();
        if self.culling.is_some() {
            let key = self.stage_key(index, Stage::Visibility);
            keys.insert(key);
            let mut reads = shared.to_vec();
            reads.push(Access::new(
                record.clone(),
                0..RECORD_BYTES,
                AccessKind::UniformRead,
            ));
            // The descriptor shape is the same as the main visibility buffers;
            // the physical outputs and tests belong to this slot.
            SecondaryVisibility::append(
                visibility.ok_or(RenderError::GraphPassMismatch)?,
                graph,
                key,
                index,
                reads,
                &mut accesses,
            )?;
        }
        let sun = self
            .sun
            .as_ref()
            .map(|sun| sun.append(graph, keys, self.key, index, shared, &mut accesses))
            .transpose()?;
        self.lighting.append(
            graph,
            keys,
            self.stage_key(index, Stage::Clusters),
            index,
            shared,
            &mut accesses,
        )?;
        if let Some(aerial) = &self.aerial {
            aerial.append(
                graph,
                keys,
                self.stage_key(index, Stage::Aerial),
                index,
                shared,
                &mut accesses,
            )?;
        }
        let mut maker = makers.cloned();
        for bytes in [VIEW_BYTES as u64, AUX_BYTES as u64] {
            let uniform = graph.resource(
                ResourceDescriptor::Buffer {
                    bytes,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                },
                imported,
            )?;
            let read = Access::new(uniform, 0..bytes, AccessKind::UniformRead);
            if let Some(draws) = &mut maker {
                draws.reads.push(read.clone());
            }
            accesses.push(read);
        }
        let surfaces = maker
            .map(|draws| {
                draws.append_graph(
                    graph,
                    keys,
                    (self.key, Some(index)),
                    self.handle.maximum_extent(),
                    &mut accesses,
                )
            })
            .transpose()?;
        accesses.extend([
            Access::new(record.clone(), 0..RECORD_BYTES, AccessKind::UniformRead),
            Access::new(colour.clone(), 0..1, AccessKind::AttachmentClear),
            Access::new(depth.clone(), 0..1, AccessKind::AttachmentClear),
        ]);
        keys.insert(self.key);
        graph.declare(
            PassKey::Secondary {
                view: crate::pass_key::pass_index(index),
                stage: SecondaryStage::Opaque,
            },
            PassBody {
                scope: PassScope::View(index as u64 + 2),
                pipeline: Some(self.key),
                accesses,
                external_side_effect: true,
            },
        );
        let reads = vec![
            Access::new(colour.clone(), 0..1, AccessKind::SampledRead),
            Access::new(depth.clone(), 0..1, AccessKind::SampledRead),
            Access::new(record, 0..RECORD_BYTES, AccessKind::UniformRead),
        ];
        Ok((
            Resources {
                colour,
                depth,
                sun,
                surfaces,
            },
            reads,
        ))
    }

    pub(super) fn upload(
        &self,
        request: &SecondaryViewRequest,
        view: &SyntheticView,
        exposure: f32,
        audience: u8,
    ) -> SecondaryViewRecord {
        let raster = view.raster_projection();
        let unjittered = glam::Mat4::from_cols_array_2d(&view.view_proj_columns());
        let [x, y, z] = view.camera_position();
        let record = SecondaryViewRecord {
            view_proj: raster.to_cols_array_2d(),
            inverse_view_proj: raster.inverse().to_cols_array_2d(),
            unjittered_view_proj: unjittered.to_cols_array_2d(),
            inverse_unjittered_view_proj: unjittered.inverse().to_cols_array_2d(),
            camera: [x, y, z, 0.0],
            extent: [
                request.extent[0] as f32,
                request.extent[1] as f32,
                self.handle.maximum_extent()[0] as f32,
                self.handle.maximum_extent()[1] as f32,
            ],
            clip_plane: request
                .clip
                .map_or([0.0; 4], crate::features::views::ViewClipPlane::equation),
            options: [
                f32::from(request.clip.is_some()),
                f32::from(request.air == ViewAir::Plane),
                request.least_pixels,
                f32::from(audience),
            ],
        };
        let mut secondary = view.view_record(view, exposure);
        secondary.audience = u32::from(audience);
        self.queue
            .write_buffer(&self.view, 0, bytemuck::bytes_of(&secondary));
        self.queue.write_buffer(
            &self.aux,
            0,
            &view.pack_aux(request.extent[0], request.extent[1]),
        );
        self.queue
            .write_buffer(self.handle.record(), 0, bytemuck::bytes_of(&record));
        record
    }
}

impl SecondaryPrepared {
    pub(super) fn update_caster_meshes(
        &self,
        queue: &wgpu::Queue,
        meshes: &[crate::visibility::MeshRecord],
    ) {
        if let Some((culling, _)) = self.sun.as_ref().and_then(|sun| sun.culling.as_ref()) {
            culling.update_meshes(queue, meshes);
        }
    }

    pub(super) fn set_caster_member_counts(&mut self, counts: crate::visibility::MemberCounts) {
        if let Some((culling, _)) = self.sun.as_mut().and_then(|sun| sun.culling.as_mut()) {
            culling.set_member_counts(counts);
        }
    }

    pub(super) fn surface<'a>(
        &'a self,
        index: usize,
        light_layout: &'a wgpu::BindGroupLayout,
        material_layout: &'a wgpu::BindGroupLayout,
    ) -> SecondarySceneSurface<'a> {
        SecondarySceneSurface {
            index,
            shader_config: self.programs.shader_config,
            shader_source: &self.programs.source,
            view_layout: &self.programs.layout,
            light_layout,
            material_layout,
            fragment_entry: self.programs.fragment_entry,
            colour_format: SCENE_FORMAT,
            depth_format: DEPTH_FORMAT,
            shadow: self.sun.as_ref().map(|sun| sun.prepared.surface()),
        }
    }
    pub(super) fn requested(&self) -> Option<SecondaryViewRequest> {
        self.handle.asked()
    }

    pub(super) fn camera(main: &SyntheticView, request: &SecondaryViewRequest) -> SyntheticView {
        if main.raster_jitter_enabled() {
            request
                .camera
                .without_jitter()
                .with_jitter_phase(main.raster_phase(), request.extent)
        } else {
            request.camera.without_jitter()
        }
    }
}

pub(super) type UploadViews = ([SecondaryViewFrame; SecondaryViewSlot::MAX_COUNT], usize);

/// Compact only after assigning the stable surface index.
pub(super) fn upload_views(
    requests: impl Iterator<Item = Option<SecondaryViewRequest>>,
    world: Option<&super::shadow::FitInputs>,
    mut upload: impl FnMut(
        usize,
        &SecondaryViewRequest,
    ) -> (SecondaryViewRecord, Option<SunCasterVolume>),
) -> Result<UploadViews, RenderError> {
    let mut frames = [SecondaryViewFrame::default(); SecondaryViewSlot::MAX_COUNT];
    let mut count = 0;
    for (index, request) in requests.enumerate() {
        let Some(request) = request else { continue };
        let (record, sun_casters) = upload(index, &request);
        frames[count] = SecondaryViewFrame {
            index,
            record,
            sun_casters,
            shadow_count: request.cascades,
            shadow_reach: request.shadow_reach,
            sun_layers: match world {
                Some(inputs) => inputs
                    .for_secondary(&request.camera, (request.cascades, request.shadow_reach))
                    .local_layers(index)?,
                None => SunLayers::default(),
            },
        };
        count += 1;
    }
    Ok((frames, count))
}

impl SecondaryPrepared {
    pub(super) fn visibility(
        &self,
        world: &crate::visibility::VisibilityPrepared,
        encoder: &mut wgpu::CommandEncoder,
        generation: u64,
        compiled: &CompiledPass,
        timings: Option<&mut crate::timing::GpuTimings>,
    ) -> Result<(), RenderError> {
        let (culling, target) = self
            .culling
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        culling
            .encode(world, target, encoder, generation, compiled, timings)?
            .then_some(())
            .ok_or(RenderError::GraphPassMismatch)
    }

    pub(super) fn clusters(
        &self,
        view: &SyntheticView,
        sources: &[SyntheticPointLight],
        encoder: &mut wgpu::CommandEncoder,
        generation: u64,
        compiled: &CompiledPass,
        timings: Option<&mut crate::timing::GpuTimings>,
    ) -> Result<(), RenderError> {
        self.lighting.update(&self.queue, sources, view)?;
        self.lighting.encode(encoder, generation, compiled, timings)
    }

    pub(super) fn update_aerial(
        &self,
        request: &SecondaryViewRequest,
        view: &SyntheticView,
        world: &crate::atmosphere::AtmospherePrepared,
    ) -> Result<&crate::atmosphere::SecondaryAerial, RenderError> {
        let mut observer = view.camera_position()[1];
        if request.air == ViewAir::Plane
            && let Some(plane) = request.clip
        {
            let equation = plane.equation();
            let camera = view.camera_position();
            let side = equation[0] * camera[0]
                + equation[1] * camera[1]
                + equation[2] * camera[2]
                + equation[3];
            if side < 0.0 {
                observer = -equation[3] / equation[1];
            }
        }
        let aerial = self.aerial.as_ref().ok_or(RenderError::GraphPassMismatch)?;

        aerial.update(&self.queue, world, &view.atmosphere_camera(), observer);
        Ok(aerial)
    }

    pub(super) fn cpu_lights(
        &self,
        view: &SyntheticView,
        sources: &[SyntheticPointLight],
    ) -> Result<(), RenderError> {
        if !self.lighting.gpu {
            self.lighting.update(&self.queue, sources, view)?;
        }
        Ok(())
    }

    pub(super) fn shadow(&self) -> Option<&ShadowPrepared> {
        self.sun.as_ref().map(|sun| &sun.prepared)
    }

    pub(super) fn caster_culling(
        &self,
    ) -> Option<&(
        crate::visibility::casters::CasterCulling,
        Vec<wgpu::BindGroup>,
    )> {
        self.sun.as_ref()?.culling.as_ref()
    }

    pub(super) fn begin<'a>(
        &self,
        recording: PassRecording<'a>,
        ids: &Resources,
        extent: [u32; 2],
        exposure_side: usize,
        owners: Option<&crate::timing::PassOwners>,
    ) -> Result<wgpu::RenderPass<'a>, RenderError> {
        let mut pass = recording.render_with_owners(
            [Some(GraphColorAttachment {
                resource: &ids.colour,
                range: 0..1,
                view: self.handle.colour(),
                clear: wgpu::Color::TRANSPARENT,
            })],
            Some(GraphDepthAttachment {
                resource: &ids.depth,
                range: 0..1,
                view: self.handle.depth(),
                clear: 0.0,
                renewed: false,
            }),
            owners,
        )?;
        pass.set_viewport(0.0, 0.0, extent[0] as f32, extent[1] as f32, 0.0, 1.0);
        pass.set_bind_group(1, &self.lighting.groups[exposure_side], &[]);
        Ok(pass)
    }

    pub(super) fn pipelines(&self) -> &[crate::device::RenderPipeline; 3] {
        &self.programs.pipelines
    }

    pub(super) fn indirect(&self) -> Option<&wgpu::Buffer> {
        self.culling.as_ref().map(|(_, target)| target.args())
    }
}

impl Resources {
    pub(super) fn sun(&self) -> Result<&ResourceId, RenderError> {
        self.sun.as_ref().ok_or(RenderError::GraphPassMismatch)
    }
}

#[cfg(test)]
pub(super) mod tests;
