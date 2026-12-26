//! What a game does to the finished picture, in the display pass that already runs: its own function over
//! every pixel, a grade, and an outline round what it marks.
//!
//! A scene without [`PictureShaders`] prepares none of these pipelines, and a picture that nothing is done to
//! is drawn by the plain display or through the lens alone.

use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3, Vec4};

use super::{LENS_BYTES, LensPicture, Text, Tone, lens};
use crate::{
    binding,
    hook::{PictureChange, PictureShader, PictureShaders},
    runtime::DeviceSite,
    shaders::wgsl,
    synthetic::SyntheticView,
};

/// How far away what is infinitely far is said to be, in metres.
const NOWHERE: f32 = 1e6;
/// How wide an outline is, in pixels of a picture of 1,080 lines.
const OUTLINE: f32 = 3.0;

/// The text of a display that a game's file draws over, or none does.
pub(crate) fn source(shader: Option<&PictureShader>, glow: bool) -> String {
    let made = if let Some(shader) = shader {
        let values = if shader.inputs().is_empty() {
            ["", ""]
        } else {
            [
                "@group(0) @binding(12) var<uniform> made_values: Inputs;\n",
                "    inputs = made_values;\n",
            ]
        };
        format!(
            "{}const MADE_BY_THE_GAME: bool = true;\n\
             fn made_by_the_game(colour: vec3<f32>, at: vec2<f32>) -> vec3<f32> {{\n\
             \x20   thrum = ThrumClocks(made.clocks.x, made.clocks.y);\n{}\
             \x20   let size = vec2<f32>(textureDimensions(scene));\n\
             \x20   let uv = at / size;\n\
             \x20   let behind = made_behind(uv);\n\
             \x20   let metres = made_metres(made_depth_at(behind));\n\
             \x20   let place = behind / made.drawn.xy * vec2(2.0, -2.0) + vec2(-1.0, 1.0);\n\
             \x20   let ray = made.ahead.xyz + made.across.xyz * place.x + made.up.xyz * place.y;\n\
             \x20   return shade_picture(PictureSample(colour, uv, size, metres, made.eye.xyz + ray * metres, thrum_tag(uv)));\n\
             }}\n",
            values[0], values[1],
        )
    } else {
        "const MADE_BY_THE_GAME: bool = false;\n\
         fn made_by_the_game(colour: vec3<f32>, at: vec2<f32>) -> vec3<f32> { return colour; }\n"
            .to_owned()
    };
    // The game's file begins the module, so that its lines are one more than their own numbers.
    format!(
        "{}{}{}\n{made}",
        shader.map_or("", PictureShader::head),
        lens::source(glow).replace("fn picture_film(", "fn lens_film("),
        wgsl!("synthetic/display/made.wgsl"),
    )
}

/// `MadePicture` of `made.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Default, PartialEq, Pod, Zeroable)]
struct MadePicture {
    clocks: [f32; 4],
    eye: [f32; 4],
    ahead: [f32; 4],
    across: [f32; 4],
    up: [f32; 4],
    drawn: [f32; 4],
    grade: [f32; 4],
    shadows: [f32; 4],
    highlights: [f32; 4],
}

const PICTURE_BYTES: u64 = size_of::<MadePicture>() as u64;
const VALUES_BYTES: u64 = size_of::<crate::hook::Block>() as u64;

impl MadePicture {
    fn new(
        change: &PictureChange,
        view: &SyntheticView,
        [drawn, output]: [[u32; 2]; 2],
        [marked, outlined]: [bool; 2],
    ) -> Self {
        let whole = Mat4::from_cols_array_2d(&view.view_proj_columns());
        let back = whole.inverse();
        let eye = Vec3::from_array(view.camera_position());
        // The distance to the near plane is what every depth is a share of.
        let near = whole.w_axis.z.abs().max(1e-6);
        let on_near = |x: f32, y: f32| {
            let at = back * Vec4::new(x, y, 1.0, 1.0);
            (at.truncate() / at.w - eye) / near
        };
        let ahead = on_near(0.0, 0.0);
        let [across, up] = [on_near(1.0, 0.0) - ahead, on_near(0.0, 1.0) - ahead];
        let shaken = if view.raster_jitter_enabled() {
            view.raster_jitter_pixels()
        } else {
            [0.0; 2]
        };
        #[expect(clippy::cast_precision_loss, reason = "a picture's sides fit a float")]
        let (size, height) = (drawn.map(|side| side as f32), output[1] as f32);
        let wide = if outlined {
            (OUTLINE * height / 1080.0).max(1.5)
        } else {
            0.0
        };
        let grade = &change.grade;
        let flat = |[x, y, z]: [f32; 3]| [x, y, z, 0.0];
        Self {
            clocks: [change.time, change.scene_time, wide, NOWHERE],
            eye: eye.extend(near).to_array(),
            ahead: flat(ahead.to_array()),
            across: flat(across.to_array()),
            up: flat(up.to_array()),
            drawn: [size[0], size[1], shaken[0], shaken[1]],
            grade: [
                grade.warmth,
                grade.saturation,
                grade.contrast,
                f32::from(u8::from(marked)),
            ],
            shadows: flat(grade.shadows),
            highlights: flat(grade.highlights),
        }
    }
}

/// What such a display reads beside what the lens reads, in the order of its bindings.
#[derive(Clone, Copy)]
pub(crate) struct MadeViews<'a> {
    /// How far away everything is, on the scene's grid.
    pub(crate) depth: &'a wgpu::TextureView,
    /// The colours of the marks, and their numbers.
    pub(crate) marks: Option<[&'a wgpu::TextureView; 2]>,
}

pub(super) fn layout() -> [wgpu::BindGroupLayoutEntry; 5] {
    let fragment = wgpu::ShaderStages::FRAGMENT;
    let flat = wgpu::TextureViewDimension::D2;
    let colour = wgpu::TextureSampleType::Float { filterable: true };
    [
        binding::texture(8, fragment, wgpu::TextureSampleType::Depth, flat),
        binding::texture(9, fragment, colour, flat),
        binding::texture(10, fragment, wgpu::TextureSampleType::Uint, flat),
        binding::uniform(11, fragment, PICTURE_BYTES),
        binding::uniform(12, fragment, VALUES_BYTES),
    ]
}

/// The displays of a scene whose finished pictures its game has a hand in, prepared beside the plain one.
#[derive(Clone)]
pub(super) struct MadeTone {
    device: DeviceSite,
    shared: PictureShaders,
    glow: bool,
    version: u64,
    /// With no file of the game's, and then with each.
    tones: Vec<(Option<PictureShader>, Tone)>,
    filter: wgpu::Sampler,
    lens: wgpu::Buffer,
    picture: wgpu::Buffer,
    values: wgpu::Buffer,
    /// What stands for the marks of a scene that has none.
    unmarked: [wgpu::TextureView; 2],
    /// The one that the next picture is drawn with.
    on: Option<usize>,
    pub(super) bend: f32,
}

fn tone(device: &DeviceSite, shader: Option<&PictureShader>, glow: bool) -> Tone {
    Tone::new(device, &Text::Made(source(shader, glow)), glow)
}

impl MadeTone {
    pub(super) fn new(
        device: &DeviceSite,
        shared: PictureShaders,
        filter: wgpu::Sampler,
        glow: bool,
    ) -> Self {
        let buffer = |size| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("made picture"),
                size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::UNIFORM,
                mapped_at_creation: false,
            })
        };
        let nothing = |format| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some("no marks"),
                    size: wgpu::Extent3d::default(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        let (version, shaders) = shared.shaders();
        let files = std::iter::once(None).chain(shaders.into_iter().map(Some));
        Self {
            tones: files
                .map(|shader| {
                    let tone = tone(device, shader.as_ref(), glow);
                    (shader, tone)
                })
                .collect(),
            filter,
            lens: buffer(LENS_BYTES),
            picture: buffer(PICTURE_BYTES),
            values: buffer(VALUES_BYTES),
            unmarked: crate::synthetic::marks::FORMATS.map(nothing),
            on: None,
            bend: 0.0,
            version,
            glow,
            shared,
            device: device.clone(),
        }
    }

    /// Take the files that a maker saved since the last picture.
    fn follow(&mut self) {
        if self.version == self.shared.version() {
            return;
        }
        let (version, shaders) = self.shared.shaders();
        self.version = version;
        self.tones.truncate(1 + shaders.len());
        for (at, shader) in (1..).zip(shaders) {
            let kept = self.tones.get(at).and_then(|(kept, _)| kept.as_ref());
            if kept != Some(&shader) {
                let made = tone(&self.device, Some(&shader), self.glow);
                let slot = (Some(shader), made);
                if at < self.tones.len() {
                    self.tones[at] = slot;
                } else {
                    self.tones.push(slot);
                }
            }
        }
    }

    /// Say what is done to the next picture. It is on for a picture that something is done to.
    pub(super) fn show(
        &mut self,
        queue: &wgpu::Queue,
        view: &SyntheticView,
        extents: [[u32; 2]; 2],
        marked: [bool; 2],
    ) {
        self.follow();
        let (change, values) = self.shared.change();
        let lens = view.lens();
        self.bend = lens.bend;
        if change.is_nothing() && !marked[1] {
            self.on = None;
            return;
        }
        let shader = change.shader.map_or(0, |shader| 1 + shader);
        self.on = Some(shader.min(self.tones.len() - 1));
        let picture = MadePicture::new(&change, view, extents, marked);
        queue.write_buffer(&self.picture, 0, bytemuck::bytes_of(&picture));
        queue.write_buffer(&self.values, 0, &values);
        queue.write_buffer(
            &self.lens,
            0,
            bytemuck::cast_slice(&LensPicture::words(lens)),
        );
    }

    /// One of its displays, whose bindings all the others take too.
    pub(super) fn first(&self) -> &Tone {
        &self.tones[0].1
    }

    /// The display of the next picture, if something is done to it.
    pub(super) fn drawn(&self) -> Option<&Tone> {
        self.on.map(|on| &self.tones[on].1)
    }

    pub(super) fn tones(&self) -> impl Iterator<Item = &Tone> {
        self.tones.iter().map(|(_, tone)| tone)
    }

    /// The bindings after those that every display has. All of its displays take the same.
    pub(super) fn entries<'a>(&'a self, views: &MadeViews<'a>) -> [wgpu::BindGroupEntry<'a>; 7] {
        let marks = views.marks.unwrap_or_else(|| self.unmarked.each_ref());
        let entry = |binding, resource| wgpu::BindGroupEntry { binding, resource };
        [
            entry(3, wgpu::BindingResource::Sampler(&self.filter)),
            entry(4, self.lens.as_entire_binding()),
            entry(8, wgpu::BindingResource::TextureView(views.depth)),
            entry(9, wgpu::BindingResource::TextureView(marks[0])),
            entry(10, wgpu::BindingResource::TextureView(marks[1])),
            entry(11, self.picture.as_entire_binding()),
            entry(12, self.values.as_entire_binding()),
        ]
    }
}
