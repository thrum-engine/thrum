//! Programs and per-picture inputs shared by shapes and model copies.

use std::cell::OnceCell;
use std::collections::HashMap;

use thrum_render::binding;
use thrum_render::contribution::{
    CasterTargets, SceneSurface, SecondaryShadowCascade, SecondaryViewFrame, SecondaryViewSlot,
};
use thrum_render::hook::{Block, SurfacePicture, SurfaceShader, SurfaceShaders, Worn};
use thrum_render::runtime::{PipelineDevice, PipelineInput, RenderPipeline};
use thrum_render::synthetic::surfaces::SurfaceStage;

use crate::draw::model::Finish;

pub(super) const LABEL: &str = "shaded surfaces";
const LIVE: &str = include_str!("../instances/live.wgsl");
const SHADED: &str = include_str!("shaded.wgsl");
const SHAPE: &str = include_str!("shape.wgsl");
const MODEL: &str = concat!(
    "var<private> scene_exposure: vec4<f32>;\n",
    include_str!("../material/model.wgsl"),
    include_str!("model.wgsl")
);

/// Bytes of one row of `shaded_values`: a file's `Inputs` in this picture and in the one before.
const VALUES: usize = 2 * size_of::<Block>();
/// Bytes of `ShadedFrame`.
pub(super) const FRAME: u64 = 48;

/// Slot zero belongs to the main eye, the others to the prepared views. A
/// sparse request list keeps its slot numbers even if some cameras are idle.
fn frame_offset(stride: u32, view: Option<usize>) -> u32 {
    stride
        * view.map_or(0, |index| {
            1 + u32::try_from(index).expect("secondary camera index")
        })
}

/// What a shaded thing's corners come from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Form {
    /// One of the scene's own shapes.
    Shape,
    /// A model that stands still.
    Mesh,
    /// Somebody in a pose.
    Skin,
}

impl Form {
    const COUNT: usize = 3;

    const fn entry(self) -> &'static str {
        match self {
            Self::Shape => "shaded_shape",
            Self::Mesh => "shaded_mesh",
            Self::Skin => "shaded_skin",
        }
    }

    fn buffers(self) -> &'static [Option<wgpu::VertexBufferLayout<'static>>] {
        use crate::instances::streams::{ATTRIBUTES, POSITIONS, ROW_STREAM, SKIN};
        match self {
            Self::Shape => &[Some(ROW_STREAM)],
            Self::Mesh => &[Some(POSITIONS), Some(ATTRIBUTES), Some(ROW_STREAM)],
            Self::Skin => &[Some(SKIN), Some(ROW_STREAM)],
        }
    }
}

/// The text of one file's shader, for the pictures of a camera or for the shadows. `model` is what it
/// draws: models, or the scene's own shapes.
pub(super) fn source(shader: &SurfaceShader, model: bool, camera: bool) -> String {
    let values = if shader.inputs().is_empty() {
        ["", ""]
    } else {
        [
            "struct ShadedValues { @size(256) now: Inputs, @size(256) before: Inputs, }\n\
             @group(3) @binding(7) var<storage, read> shaded_values: array<ShadedValues>;\n",
            "    if before { inputs = shaded_values[row].before; } else { inputs = shaded_values[row].now; }\n",
        ]
    };
    let offset = if shader.reach().is_some() {
        "    let by = move_surface(sample);\n    return by * min(1.0, REACH / max(length(by), 1e-6));\n"
    } else {
        "    return vec3(0.0);\n"
    };
    let veil = match (shader.veils(), camera) {
        (false, _) => "",
        (true, true) => {
            "    thrum_pixel = pixel + floor(5.588238 * f32(view.jitter_phase % 64u));\n"
        }
        (true, false) => "    thrum_pixel = pixel;\n",
    };
    let seen_from = if camera {
        "var<private>"
    } else {
        "@group(0) @binding(0) var<uniform>"
    };
    format!(
        "{}{}const LIVE_GROUP: u32 = 3u;\n{LIVE}\n{}\
         {seen_from} shaded_seen_from: mat4x4<f32>;\n\
         const SHADED_CASTS: bool = {};\n\
         const SHADED_MOVES: bool = {};\n\
         const SHADED_GOES_ON: bool = {};\n\
         const SHADED_MODEL: bool = {model};\n\
         fn shaded_ready(row: u32, before: bool) {{\n\
         \x20   let clocks = select(shaded_frame.clocks.xy, shaded_frame.clocks.zw, before);\n\
         \x20   thrum = ThrumClocks(clocks.x, clocks.y);\n{}}}\n\
         fn shaded_on(pixel: vec2<f32>) {{\n{veil}}}\n\
         fn shaded_offset(sample: PointSample) -> vec3<f32> {{\n{offset}}}\n\
         {SHADED}\n{}",
        shader.head(),
        SurfaceStage::library(!model, camera),
        values[0],
        !camera,
        shader.reach().is_some(),
        shader.keeps_changing(),
        values[1],
        if model { MODEL } else { SHAPE },
    )
}

/// One pass that shaded things are drawn in.
struct Pass {
    layout: PipelineInput<wgpu::PipelineLayout>,
    camera: bool,
    unclipped_depth: bool,
    depth: wgpu::TextureFormat,
    targets: Vec<Option<wgpu::ColorTargetState>>,
    fragment: &'static str,
    /// By the shader, the form and the finish.
    made: Vec<OnceCell<RenderPipeline>>,
}

/// One file as the device has it.
struct Program {
    shader: SurfaceShader,
    /// For the pictures, and for the shadows.
    modules: [OnceCell<PipelineInput<wgpu::ShaderModule>>; 2],
}

/// Everything that draws some forms with the surface shaders of one scene.
pub(crate) struct Programs {
    device: PipelineDevice,
    pub(crate) stage: SurfaceStage,
    rows: PipelineInput<wgpu::BindGroupLayout>,
    /// What the shaders have to be ready for.
    wearers: Vec<(Form, Finish)>,
    version: u64,
    files: Vec<Program>,
    kept: Pass,
    picked: Pass,
    casts: CasterTargets<Pass>,
}

/// Bind vertices and draw indices together. A live arena can be inherited after preparation.
pub(crate) struct ShadedBindings {
    rows: wgpu::Buffer,
    mesh: [wgpu::Buffer; 2],
    group: wgpu::BindGroup,
    frame_stride: u32,
}

impl ShadedBindings {
    pub(super) fn bind_indices(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_index_buffer(self.mesh[1].slice(..), wgpu::IndexFormat::Uint32);
    }

    pub(crate) fn bind(&self, pass: &mut wgpu::RenderPass<'_>, view: Option<usize>) {
        pass.set_bind_group(3, &self.group, &[frame_offset(self.frame_stride, view)]);
    }

    pub(crate) fn matches(&self, programs: &Programs, rows: &wgpu::Buffer) -> bool {
        self.rows == *rows && self.mesh == programs.stage.mesh()
    }
}

impl Programs {
    pub(super) fn device(&self) -> &PipelineDevice {
        &self.device
    }

    /// `None` for a scene whose things wear no such shader.
    pub(crate) fn new(surface: &SceneSurface<'_>) -> Option<Self> {
        let stage = surface.surfaces?.clone();
        let device = surface.device;
        let corners = wgpu::ShaderStages::VERTEX;
        let both = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let rows = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(LABEL),
            entries: &[
                binding::storage(4, corners, true, 0),
                binding::storage(5, corners, true, 0),
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: both,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: wgpu::BufferSize::new(FRAME),
                    },
                    count: None,
                },
                binding::storage(7, both, true, VALUES as u64),
            ],
        });
        let layout = |view: &wgpu::BindGroupLayout| {
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some(LABEL),
                bind_group_layouts: &[Some(view), None, Some(surface.material_layout), Some(&rows)],
                immediate_size: 0,
            })
        };
        let camera = layout(surface.view_layout);
        let kept = Pass {
            layout: camera.clone(),
            camera: true,
            unclipped_depth: false,
            depth: SurfaceStage::DEPTH,
            targets: SurfaceStage::TARGETS
                .map(|format| Some(format.into()))
                .to_vec(),
            fragment: "shaded_kept",
            made: Vec::new(),
        };
        let nothing = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            })
        };
        let picked = Pass {
            layout: camera,
            camera: true,
            unclipped_depth: false,
            depth: surface.depth_format,
            targets: surface.color_formats.map(nothing).to_vec(),
            fragment: "shaded_holes",
            made: Vec::new(),
        };
        let casts = CasterTargets::new(surface, |view| Pass {
            layout: layout(view.view_layout),
            camera: false,
            unclipped_depth: view.unclipped_depth,
            depth: view.depth_format,
            targets: Vec::new(),
            fragment: "shaded_holes",
            made: Vec::new(),
        });
        let mut programs = Self {
            device: device.clone(),
            stage,
            rows,
            wearers: Vec::new(),
            version: 0,
            files: Vec::new(),
            kept,
            picked,
            casts,
        };
        programs.take_up();
        Some(programs)
    }

    /// Draw with the shaders as they are now, and compile what they need.
    pub(crate) fn follow(&mut self) {
        if self.stage.shaders.version() != self.version {
            self.take_up();
        }
    }

    fn take_up(&mut self) {
        let (version, shaders) = self.stage.shaders.shaders();
        self.version = version;
        let kept = |shader: &SurfaceShader| self.files.iter().position(|it| it.shader == *shader);
        // A file that was not saved keeps what was made of it.
        let from: Vec<Option<usize>> = shaders.iter().map(kept).collect();
        let mut last: Vec<_> = std::mem::take(&mut self.files)
            .into_iter()
            .map(Some)
            .collect();
        self.files = shaders
            .into_iter()
            .zip(&from)
            .map(|(shader, from)| {
                let same = from.and_then(|from| last[from].take());
                same.unwrap_or_else(|| Program {
                    shader,
                    modules: [const { OnceCell::new() }; 2],
                })
            })
            .collect();
        let passes = [&mut self.kept, &mut self.picked].into_iter();
        for pass in passes.chain(self.casts.iter_mut()) {
            pass.keep(&from);
        }
        self.prepare();
    }

    /// Have every shader ready for these from now on.
    pub(crate) fn dress(&mut self, wearers: impl IntoIterator<Item = (Form, Finish)>) {
        for wearer in wearers {
            if !self.wearers.contains(&wearer) {
                self.wearers.push(wearer);
            }
        }
        self.prepare();
    }

    /// Compile everything that a picture may ask for.
    fn prepare(&self) {
        for shader in 0..self.files.len() {
            for &(form, finish) in &self.wearers {
                self.pipeline(&self.kept, shader, form, finish);
                if self.casts_its_own(shader) {
                    for pass in self.casts.iter() {
                        self.pipeline(pass, shader, form, finish);
                    }
                }
            }
        }
    }

    /// How this file is drawn on something of `finish`, so that what draws the same is made once.
    fn finish(&self, pass: &Pass, shader: usize, finish: Finish) -> Finish {
        let both = !pass.camera || self.files[shader].shader.cuts();
        finish.seen_from_behind(both)
    }

    fn pipeline<'a>(
        &'a self,
        pass: &'a Pass,
        shader: usize,
        form: Form,
        finish: Finish,
    ) -> &'a RenderPipeline {
        let finish = self.finish(pass, shader, finish);
        let place = (shader * Form::COUNT + form as usize) * Finish::COUNT + finish.index();
        pass.made[place].get_or_init(|| self.compile(pass, shader, form, finish))
    }

    fn compile(&self, pass: &Pass, shader: usize, form: Form, finish: Finish) -> RenderPipeline {
        let program = &self.files[shader];
        let module = program.modules[usize::from(!pass.camera)].get_or_init(|| {
            let source = source(&program.shader, form != Form::Shape, pass.camera);
            self.device
                .create_shader_module(wgpu::ShaderModuleDescriptor {
                    label: Some(LABEL),
                    source: wgpu::ShaderSource::Wgsl(source.into()),
                })
        });
        let cutout = [("model_cutout", f64::from(finish.cutout()))];
        let constants = if form == Form::Shape {
            &[][..]
        } else {
            &cutout
        };
        let holes = program.shader.cuts() || finish.cutout();
        self.device.render(&wgpu::RenderPipelineDescriptor {
            label: Some(LABEL),
            layout: Some(&pass.layout),
            vertex: wgpu::VertexState {
                module,
                entry_point: Some(form.entry()),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                buffers: form.buffers(),
            },
            primitive: wgpu::PrimitiveState {
                cull_mode: (!finish.two_sided()).then_some(wgpu::Face::Back),
                unclipped_depth: pass.unclipped_depth,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: pass.depth,
                depth_write_enabled: Some(true),
                depth_compare: Some(wgpu::CompareFunction::Greater),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState::default(),
            fragment: (pass.camera || holes).then_some(wgpu::FragmentState {
                module,
                entry_point: Some(pass.fragment),
                compilation_options: wgpu::PipelineCompilationOptions {
                    constants,
                    ..Default::default()
                },
                targets: &pass.targets,
            }),
            multiview_mask: None,
            cache: None,
        })
    }

    /// Whether there is a shader of this number.
    pub(crate) fn has(&self, shader: usize) -> bool {
        shader < self.files.len()
    }

    pub(crate) fn casts_its_own(&self, shader: usize) -> bool {
        self.files[shader].shader.casts_its_own()
    }

    /// How far a file may move a point, in metres.
    pub(crate) fn reach(&self, shader: usize) -> f32 {
        self.files[shader].shader.reach().unwrap_or(0.0)
    }

    pub(crate) fn kept(&self, shader: usize, form: Form, finish: Finish) -> &RenderPipeline {
        self.pipeline(&self.kept, shader, form, finish)
    }

    pub(crate) fn picked(&self, shader: usize, form: Form, finish: Finish) -> &RenderPipeline {
        self.pipeline(&self.picked, shader, form, finish)
    }

    /// What draws its shadow into one map.
    pub(crate) fn cast(
        &self,
        map: Option<&SecondaryShadowCascade>,
        (shader, form, finish): (usize, Form, Finish),
    ) -> Option<&RenderPipeline> {
        let pass = self.casts.get(map)?;
        Some(self.pipeline(pass, shader, form, finish))
    }

    /// Bind the rows that a list wrote, with what their files read.
    pub(crate) fn bind(&self, rows: &wgpu::Buffer, values: &Values) -> ShadedBindings {
        let mesh = self.stage.mesh();
        let resources = [rows, &mesh[0], &values.frame, &values.buffer];
        let entries: Vec<_> = (4..)
            .zip(resources)
            .map(|(binding, buffer)| wgpu::BindGroupEntry {
                binding,
                resource: if binding == 6 {
                    wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer,
                        offset: 0,
                        size: wgpu::BufferSize::new(FRAME),
                    })
                } else {
                    buffer.as_entire_binding()
                },
            })
            .collect();
        let group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(LABEL),
            layout: &self.rows,
            entries: &entries,
        });
        ShadedBindings {
            rows: rows.clone(),
            mesh,
            group,
            frame_stride: values.frame_stride,
        }
    }
}

impl Pass {
    /// Move what was made of the files that stay to their places, and make room for the others.
    fn keep(&mut self, from: &[Option<usize>]) {
        const EACH: usize = Form::COUNT * Finish::COUNT;
        let mut last = std::mem::take(&mut self.made);
        for from in from {
            let mine = from.map(|from| from * EACH..(from + 1) * EACH);
            match mine.and_then(|mine| last.get_mut(mine)) {
                Some(mine) => self.made.extend(mine.iter_mut().map(std::mem::take)),
                None => self.made.extend((0..EACH).map(|_| OnceCell::new())),
            }
        }
    }
}

/// What tells the values of one thing from those of another.
type Key = (usize, [(u32, u32); thrum_render::hook::OWN_VALUES]);

fn key(worn: &Worn) -> Key {
    (
        worn.shader,
        worn.own.map(|(field, value)| (field, value.to_bits())),
    )
}

/// The samples of this camera and its last submitted picture. A shape's
/// previous inputs have to travel with its previous transform between views.
#[derive(Default)]
pub(super) struct Samples {
    blocks: [HashMap<Key, Block>; 2],
    pictures: [SurfacePicture; 2],
    // A changed program may alter a shadow even when every input stays put.
    versions: [u64; 2],
}

/// What the files read in one picture: their clocks, and a row of values for whatever differs in them.
pub(crate) struct Values {
    queue: wgpu::Queue,
    device: PipelineDevice,
    frame: wgpu::Buffer,
    frame_stride: u32,
    buffer: wgpu::Buffer,
    samples: Samples,
    // When a newcomer and a returning shape wear the same material,
    // only the latter reads the shared inputs as they were last picture.
    rows: HashMap<(Key, Option<Key>), u32>,
    data: Vec<u8>,
}

impl Values {
    pub(super) fn buffer(&self) -> &wgpu::Buffer {
        &self.buffer
    }

    pub(super) fn queue(&self) -> &wgpu::Queue {
        &self.queue
    }

    pub(super) fn exchange(&mut self, parked: &mut Samples) {
        std::mem::swap(&mut self.samples, parked);
    }

    pub(crate) fn new(device: &PipelineDevice, queue: &wgpu::Queue) -> Self {
        let alignment = device.limits().min_uniform_buffer_offset_alignment;
        let frame_stride = u32::try_from(FRAME)
            .expect("frame size")
            .next_multiple_of(alignment);
        Self {
            frame_stride,
            queue: queue.clone(),
            device: device.clone(),
            frame: device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(LABEL),
                size: u64::from(frame_stride) * (1 + SecondaryViewSlot::MAX_COUNT as u64),
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            buffer: Self::room(device, 4),
            samples: Samples::default(),
            rows: HashMap::new(),
            data: Vec::new(),
        }
    }

    fn room(device: &PipelineDevice, rows: usize) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(LABEL),
            size: (rows * VALUES) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    /// Begin a picture.
    pub(crate) fn begin(&mut self, shaders: &SurfaceShaders) {
        self.samples.blocks[0].clear();
        self.rows.clear();
        self.data.clear();
        self.samples.pictures[0] = shaders.picture();
        self.samples.versions[0] = shaders.version();
    }

    /// The row that something reads which wears `now`, and wore `before` in the last picture.
    pub(crate) fn row(
        &mut self,
        shaders: &SurfaceShaders,
        now: &Worn,
        before: Option<&Worn>,
    ) -> u32 {
        let own = key(now);
        let block = *self.samples.blocks[0]
            .entry(own)
            .or_insert_with(|| shaders.block(now));
        // Where the last picture had none of it, it stood as it does.
        let last = before
            .map(key)
            .filter(|last| self.samples.blocks[1].contains_key(last));
        let old = last.map_or(block, |last| self.samples.blocks[1][&last]);
        let next = self.data.len() / VALUES;
        *self.rows.entry((own, last)).or_insert_with(|| {
            self.data.extend_from_slice(&block);
            self.data.extend_from_slice(&old);
            // A row has sixteen bits of a copy's options.
            u32::try_from(next).unwrap_or(0).min(0xffff)
        })
    }

    /// Whether the last picture showed what wears this otherwise, for its values or its clocks.
    pub(crate) fn changes(&self, programs: &Programs, now: &Worn, before: &Worn) -> bool {
        let shader = &programs.files[now.shader].shader;
        let block = programs.stage.shaders.block(now);
        self.samples.versions[0] != self.samples.versions[1]
            || now.shader != before.shader
            || shader.goes_on(&self.samples.pictures[1], &self.samples.pictures[0])
            || self.samples.blocks[1].get(&key(before)) != Some(&block)
    }

    /// Write what this picture reads. `glow` is what a glow of 1 is worth in the materials.
    pub(crate) fn write(&mut self, camera: [f32; 3], glow: f32) -> bool {
        let grown = self.data.len() as u64 > self.buffer.size();
        if grown {
            let rows = (self.data.len() / VALUES).next_power_of_two();
            self.buffer = Self::room(&self.device, rows);
        }
        if !self.data.is_empty() {
            self.queue.write_buffer(&self.buffer, 0, &self.data);
        }
        self.write_frame(None, camera, glow, [0.0; 4]);
        grown
    }

    /// The material inputs and the geometry are shared. Each camera keeps
    /// its own eye and clipping plane until all its draws have been submitted.
    pub(crate) fn write_views(&self, views: &[SecondaryViewFrame], glow: f32) {
        for view in views {
            let [x, y, z, _] = view.record.camera;
            self.write_frame(Some(view.index), [x, y, z], glow, view.record.clip_plane);
        }
    }

    fn write_frame(&self, view: Option<usize>, camera: [f32; 3], glow: f32, clip: [f32; 4]) {
        let [now, before] = self.samples.pictures;
        let [x, y, z] = camera;
        let frame = [
            [now.time, now.scene_time, before.time, before.scene_time],
            [x, y, z, glow],
            clip,
        ];
        let offset = frame_offset(self.frame_stride, view);
        self.queue
            .write_buffer(&self.frame, u64::from(offset), bytemuck::cast_slice(&frame));
    }

    /// This picture is the last one now.
    pub(crate) fn submitted(&mut self) {
        self.samples.blocks.swap(0, 1);
        self.samples.pictures[1] = self.samples.pictures[0];
        self.samples.versions[1] = self.samples.versions[0];
    }
}

#[cfg(test)]
pub(super) mod inspection {
    use super::{SurfacePicture, VALUES, Values};

    pub(in crate::shaded) fn recorded(values: &Values) -> (&[u8], usize, &SurfacePicture) {
        (&values.data, VALUES, &values.samples.pictures[1])
    }
}
