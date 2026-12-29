//! The contribution that draws a picture's records over the finished scene, before it is rebuilt at
//! the window's size: decals first, on what they lie on, and then everything that hangs in the air.
#[cfg(not(target_arch = "wasm32"))]
use crate::contribution::FeatureEffects as _;
use std::sync::Arc;

use crate::{
    binding,
    contribution::{
        AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, ContributionFrame, ContributionPasses,
        EffectCadence, EffectGraph, FeatureEntry, QualityError, QualityInvalidation, QualityKnob,
        QualitySettings, SceneDrawStage, SceneSurface, ShadowBounds,
    },
    memory::MemoryHeld,
    pick::{PickView, Thing},
    runtime::{FrameError, PipelineDevice, PipelineInput, RenderPipeline},
    timing::{ContributedPass, PassOwners},
};

use super::{Batch, DEEP, DRAWN, Mark, Ordering, PASS, Picture, Quad, Shared, Source};

/// The name of the control by which fewer particles are thrown, on a device that cannot keep up.
const THROWN: &str = "particles.thrown_percent";

pub(super) struct Drawer {
    shared: Arc<Shared>,
    capacity: u32,
    decals: usize,
    quality: QualitySettings,
    gpu: Option<Gpu>,
    /// What this picture draws.
    quads: Vec<Batch>,
    marks: Vec<Batch>,
    /// What each quad is a piece of.
    sources: Vec<Source>,
}

/// What a device holds.
struct Gpu {
    queue: wgpu::Queue,
    device_generation: u64,
    draw_quads: RenderPipeline,
    draw_marks: RenderPipeline,
    layout: PipelineInput<wgpu::BindGroupLayout>,
    quads: wgpu::Buffer,
    marks: wgpu::Buffer,
    numbers: wgpu::Buffer,
    sampler: wgpu::Sampler,
    /// Stands in for a sheet where nothing reads one.
    blank: wgpu::TextureView,
    /// One without a sheet, and then one for each of the `sheets`.
    groups: Vec<wgpu::BindGroup>,
    /// What the last picture was written for.
    sheets: Option<Arc<crate::sprite::SpriteSheetPublication>>,
    device: PipelineDevice,
}

fn pass() -> AfterOpaquePass {
    AfterOpaquePass {
        name: PASS.into(),
        kind: AfterOpaqueKind::LitRender,
        cadence: EffectCadence::Skippable,
        accesses: Vec::new(),
        depth: true,
        write_depth: false,
        refraction: false,
        images: AfterOpaqueImages::None,
    }
}

fn entries() -> [wgpu::BindGroupLayoutEntry; 5] {
    let (vertex, fragment) = (wgpu::ShaderStages::VERTEX, wgpu::ShaderStages::FRAGMENT);
    [
        binding::storage(0, vertex, true, size_of::<Quad>() as u64),
        binding::storage(1, vertex, true, size_of::<Mark>() as u64),
        binding::uniform(2, vertex | fragment, 16),
        binding::texture(
            3,
            fragment,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2Array,
        ),
        binding::sampler(4, fragment, wgpu::SamplerBindingType::Filtering),
    ]
}

/// The shader of the quads and the decals. The `lent` part is the scene's own.
pub(super) fn source(lent: &str) -> String {
    let deep = format!("const DEEP: f32 = {DEEP:?};");
    [
        lent,
        &deep,
        include_str!("scene.wgsl"),
        include_str!("quads.wgsl"),
        include_str!("decals.wgsl"),
    ]
    .join("\n")
}

impl Drawer {
    pub(super) fn new(shared: Arc<Shared>, capacity: u32, decals: usize) -> Self {
        Self {
            shared,
            capacity: capacity.max(1),
            decals: decals.max(1),
            quality: QualitySettings::new(vec![QualityKnob {
                name: THROWN.into(),
                effect: "Parts of a hundred of the asked particles that new bursts and streams throw",
                value: 100,
                range: 10..=100,
                invalidation: QualityInvalidation::None,
                governor_steps: Some([100, 60, 30]),
            }])
            .expect("one control inside its range"),
            gpu: None,
            quads: Vec::new(),
            marks: Vec::new(),
            sources: Vec::new(),
        }
    }

    fn prepare(&self, surface: &SceneSurface<'_>) -> Result<Gpu, FrameError> {
        let device = surface.device;
        let own = entries();
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(PASS),
            entries: &own,
        });
        let pass = pass();
        let light = surface
            .late_light_source()
            .ok_or(FrameError::InvalidState("Draw3d needs a scene with a sky"))?;
        let text = source(&light);
        let module = crate::shaders::compile_effect(device, PASS, &text);
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(PASS),
            bind_group_layouts: &[
                Some(surface.view_layout),
                Some(surface.light_layout),
                Some(&pass.input_layout(device)),
                Some(&layout),
            ],
            immediate_size: 0,
        });
        let pipeline = |label, [vertex, fragment]: [&str; 2], cull_mode, targets: &[_]| {
            device.render(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleStrip,
                    cull_mode,
                    ..wgpu::PrimitiveState::default()
                },
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &module,
                    entry_point: Some(fragment),
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                    targets,
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let over = |format, write_mask| {
            Some(wgpu::ColorTargetState {
                format,
                blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                write_mask,
            })
        };
        let [colour, motion, reactive] = surface.color_formats;
        let colour = over(colour, wgpu::ColorWrites::COLOR);
        // A mark takes the motion of what it is on. No more is written of it than its colour.
        let kept = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            })
        };
        let buffer = |label, size: usize, usage| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: size as u64,
                usage: usage | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let bytes = u64::from(self.capacity) * size_of::<Quad>() as u64;
        if bytes > surface.limits.max_storage_buffer_binding_size {
            return Err(FrameError::InvalidState(
                "a scene's max_particles is more than this device can draw",
            ));
        }
        let mut gpu = Gpu {
            queue: surface.queue.clone(),
            device_generation: surface.generation,
            draw_quads: pipeline(
                "particles and lines",
                ["quad_vertex", "quad_fragment"],
                None,
                &[
                    colour.clone(),
                    over(motion, wgpu::ColorWrites::ALL),
                    over(reactive, wgpu::ColorWrites::ALL),
                ],
            ),
            // The far sides of a box show when the eye is inside it too.
            draw_marks: pipeline(
                "decals",
                ["mark_vertex", "mark_fragment"],
                Some(wgpu::Face::Front),
                &[colour, kept(motion), kept(reactive)],
            ),
            quads: buffer(
                "particles and lines",
                self.capacity as usize * size_of::<Quad>(),
                wgpu::BufferUsages::STORAGE,
            ),
            marks: buffer(
                "decals",
                self.decals * size_of::<Mark>(),
                wgpu::BufferUsages::STORAGE,
            ),
            numbers: buffer("a picture's numbers", 16, wgpu::BufferUsages::UNIFORM),
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some(PASS),
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                ..wgpu::SamplerDescriptor::default()
            }),
            blank: device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("no sheet"),
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format: wgpu::TextureFormat::Rgba8Unorm,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2Array),
                    ..wgpu::TextureViewDescriptor::default()
                }),
            groups: Vec::new(),
            sheets: None,
            device: device.clone(),
            layout,
        };
        gpu.groups = vec![gpu.group(&gpu.blank)];
        Ok(gpu)
    }
}

/// Keep the permanent blank binding at index zero. Whether pages must be
/// bound this frame is independent of writing the particle and decal buffers.
fn follow_sheets<G>(
    groups: &mut Vec<G>,
    current: &mut Option<Arc<crate::sprite::SpriteSheetPublication>>,
    picture: &Picture,
    device: u64,
    drawing: bool,
) -> bool {
    let offered = picture
        .sheets
        .as_ref()
        .filter(|page| page.device_generation == device);
    match (offered, current.as_ref()) {
        (Some(new), Some(old)) if Arc::ptr_eq(new, old) => return false,
        (None, None) => return false,
        _ => {}
    }
    groups.truncate(1);
    *current = offered.filter(|_| drawing).cloned();
    current.is_some()
}

impl Gpu {
    fn group(&self, sheet: &wgpu::TextureView) -> wgpu::BindGroup {
        let resources = [
            self.quads.as_entire_binding(),
            self.marks.as_entire_binding(),
            self.numbers.as_entire_binding(),
            wgpu::BindingResource::TextureView(sheet),
            wgpu::BindingResource::Sampler(&self.sampler),
        ];
        let entries: Vec<_> = (0..)
            .zip(resources)
            .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
            .collect();
        self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(PASS),
            layout: &self.layout,
            entries: &entries,
        })
    }

    fn upload(&mut self, picture: &Picture, capacity: u32, tall: u32, drawing: bool) {
        if follow_sheets(
            &mut self.groups,
            &mut self.sheets,
            picture,
            self.device_generation,
            drawing,
        ) {
            let sheets = picture.sheets.iter().flat_map(|offered| &offered.sheets);
            let groups: Vec<_> = sheets.map(|page| self.group(&page.view)).collect();
            self.groups.extend(groups);
        }
        if !drawing {
            return;
        }
        let quads = &picture.quads[..picture.quads.len().min(capacity as usize)];
        self.queue
            .write_buffer(&self.quads, 0, bytemuck::cast_slice(quads));
        self.queue
            .write_buffer(&self.marks, 0, bytemuck::cast_slice(&picture.marks));
        #[expect(clippy::cast_precision_loss, reason = "a picture's height in pixels")]
        let pixel = 1.0 / tall.max(1) as f32;
        let numbers = [pixel, 0.0, 0.0, 0.0];
        self.queue
            .write_buffer(&self.numbers, 0, bytemuck::bytes_of(&numbers));
    }

    fn draw(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &RenderPipeline,
        corners: u32,
        batches: &[Batch],
    ) {
        if batches.is_empty() {
            return;
        }
        pass.set_pipeline(pipeline);
        for batch in batches {
            let group = batch.sheet.map_or(0, |sheet| sheet + 1);
            if let Some(group) = self.groups.get(group) {
                pass.set_bind_group(3, group, &[]);
                pass.draw(0..corners, batch.records.clone());
            }
        }
    }
}

impl Gpu {
    /// Draw only the records that `of` names.
    fn draw_alone(
        &self,
        pass: &mut wgpu::RenderPass<'_>,
        pipeline: &RenderPipeline,
        corners: u32,
        batches: &[Batch],
        of: impl Fn(u32) -> bool,
    ) {
        for batch in batches {
            for record in batch.records.clone().filter(|&record| of(record)) {
                let alone = Batch {
                    sheet: batch.sheet,
                    records: record..record + 1,
                };
                self.draw(pass, pipeline, corners, &[alone]);
            }
        }
    }
}

/// These are the ranges and pick identities of one screen, independent
/// of the GPU upload buffers reused by successive queue submissions.
#[derive(Default)]
pub(super) struct Batches {
    quads: Vec<Batch>,
    marks: Vec<Batch>,
    sources: Vec<Source>,
}
impl crate::contribution::RenderFeature for Drawer {
    type ViewState = Batches;
    fn capabilities(&self) -> crate::contribution::FeatureCapabilities {
        use crate::contribution::{
            FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
        };
        FeatureCapabilities {
            slot: FeatureSlot::Draw3d,
            shadows: ShadowCapability::None,
            views: ViewSupport::Primary,
            ray_instances: false,
        }
    }

    fn exchange_view(&mut self, view: &mut Self::ViewState) {
        use std::mem::swap;
        swap(&mut self.quads, &mut view.quads);
        swap(&mut self.marks, &mut view.marks);
        swap(&mut self.sources, &mut view.sources);
    }
}

impl crate::contribution::FeatureDraw for Drawer {
    fn pass_owners(&self, pass: ContributedPass) -> PassOwners {
        match pass {
            ContributedPass::Upload | ContributedPass::AfterOpaque(_) => {
                PassOwners::system("particles")
            }
            // It draws in a pass of its own, never in the scene's.
            _ => PassOwners::none(),
        }
    }

    fn draw_stages(&self) -> Vec<SceneDrawStage> {
        Vec::new()
    }
}
impl crate::contribution::FeatureLate for Drawer {
    fn after_opaque_runs(&self, _: usize, _: &ContributionFrame) -> bool {
        !(self.quads.is_empty() && self.marks.is_empty())
    }

    fn draw_after_opaque(&self, _: usize, pass: &mut wgpu::RenderPass<'_>, _: &ContributionFrame) {
        let Some(gpu) = &self.gpu else { return };
        gpu.draw(pass, &gpu.draw_marks, 14, &self.marks);
        gpu.draw(pass, &gpu.draw_quads, 4, &self.quads);
    }
}
impl crate::contribution::FeaturePicking for Drawer {
    fn late_things(&self, _: usize, view: &PickView, _: &ContributionFrame) -> Vec<Thing> {
        let picture = self.shared.picture();
        let marks = picture.marks.iter().enumerate();
        let marks = marks
            .filter(|(_, mark)| super::pick::mark_reaches(mark, view))
            .map(|(index, _)| Source::of(Source::Decal, index));
        // A burst is one thing, as near as the nearest of its particles on the pixel.
        let mut near: Vec<Source> = Vec::new();
        for (quad, &source) in picture.quads.iter().zip(&picture.sources) {
            if super::pick::quad_reaches(quad, view) {
                near.retain(|known| *known != source);
                near.push(source);
            }
        }
        let things = marks.chain(near).map(|source| Thing::Piece {
            system: DRAWN,
            key: source.key(),
            part: 0,
        });
        things.collect()
    }

    fn draw_late_thing(
        &self,
        _: usize,
        thing: &Thing,
        pass: &mut wgpu::RenderPass<'_>,
        _: &ContributionFrame,
    ) {
        let (Some(gpu), Thing::Piece { key, .. }) = (&self.gpu, thing) else {
            return;
        };
        let source = Source::from_key(*key);
        if let Source::Decal(index) = source {
            gpu.draw_alone(pass, &gpu.draw_marks, 14, &self.marks, |at| at == index);
        } else {
            gpu.draw_alone(pass, &gpu.draw_quads, 4, &self.quads, |at| {
                self.sources.get(at as usize) == Some(&source)
            });
        }
    }

    fn thing_bounds(&self, thing: &Thing) -> Option<ShadowBounds> {
        let Thing::Piece { system, key, .. } = thing else {
            return None;
        };
        (*system == DRAWN)
            .then(|| super::pick::bounds(&self.shared.picture(), Source::from_key(*key)))
            .flatten()
    }
}
impl crate::contribution::FeatureShadows for Drawer {}
impl crate::contribution::FeatureCameras for Drawer {}
impl crate::contribution::FeatureEffects for Drawer {
    fn effect_graph(&self) -> EffectGraph {
        EffectGraph {
            late_sun_visibility: true,
            after_opaque: vec![pass()],
            ..EffectGraph::default()
        }
    }
}
impl crate::contribution::FeatureQuality for Drawer {
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.quality.knobs().to_vec()
    }

    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        self.quality.set(name, value)
    }

    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        let changed = self.quality.commit();
        let thrown = self.quality.knobs()[0].value;
        self.shared.thrown.store(thrown, Ordering::Relaxed);
        changed
    }
}
impl FeatureEntry for Drawer {
    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<crate::contribution::ContributionCandidate, FrameError> {
        let gpu = self.prepare(surface)?;
        Ok(crate::contribution::ContributionCandidate::new(
            self.passes(),
            self.effect_graph(),
            move |drawer: &mut Self| drawer.gpu = Some(gpu),
        ))
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.gpu = Some(self.prepare(surface)?);
        Ok(())
    }

    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let picture = self.shared.picture();
        self.quads.clone_from(&picture.batches);
        self.marks.clone_from(&picture.mark_batches);
        self.sources.clone_from(&picture.sources);
        let drawing = !(self.quads.is_empty() && self.marks.is_empty());
        if let Some(gpu) = &mut self.gpu {
            gpu.upload(&picture, self.capacity, frame.render_extent[1], drawing);
        }
    }

    fn memory(&self) -> Vec<MemoryHeld> {
        let parts = self.gpu.iter().flat_map(|gpu| {
            [
                ("particles and lines".into(), gpu.quads.size()),
                ("decals".into(), gpu.marks.size()),
            ]
        });
        vec![MemoryHeld {
            owner: "particles".into(),
            parts: parts.collect(),
            missing: None,
        }]
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Picture, follow_sheets};
    use crate::sprite::SpriteSheetPublication;

    fn pages(generation: u64, device_generation: u64) -> Arc<SpriteSheetPublication> {
        Arc::new(SpriteSheetPublication {
            generation,
            device_generation,
            sheets: Vec::new(),
            paint_stamp: None,
        })
    }

    #[test]
    fn idle_frames_retire_replaced_pages_without_binding_new_or_cross_device_views() {
        let mut current = None;
        let mut groups = vec![Arc::new("blank")];
        let mut frame = Picture::default();
        let old = pages(1, 7);
        let watched = Arc::downgrade(&old);
        frame.sheets = Some(old);
        assert!(follow_sheets(&mut groups, &mut current, &frame, 7, true));
        let group = Arc::new("leased sheet");
        let binding = Arc::downgrade(&group);
        groups.push(group);
        assert!(!follow_sheets(&mut groups, &mut current, &frame, 7, false));
        assert!(binding.upgrade().is_some(), "an unchanged page was rebound");
        frame.sheets = Some(pages(2, 7));
        assert!(!follow_sheets(&mut groups, &mut current, &frame, 7, false));
        assert!(
            watched.upgrade().is_none(),
            "idle frame pinned the old publication"
        );
        assert!(
            binding.upgrade().is_none(),
            "idle frame retained a texture binding"
        );
        assert_eq!(groups.len(), 1);
        assert!(current.is_none(), "bound replacement without a draw");
        assert!(follow_sheets(&mut groups, &mut current, &frame, 7, true));
        assert!(!follow_sheets(&mut groups, &mut current, &frame, 8, true));
        assert!(
            current.is_none(),
            "retained a publication from another device"
        );
        frame.sheets = None;
        assert!(!follow_sheets(&mut groups, &mut current, &frame, 8, false));
    }
}
