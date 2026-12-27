//! The contribution that draws airborne weather over the finished scene:
//! half-resolution volumetric fog Sun shafts with depth-aware bilateral blur,
//! rain streaks/splashes/veils, falling snow, wind-blown spindrift, saltating sand/dust,
//! tumbling leaves, and branching lightning bolts.

use std::sync::PoisonError;

#[cfg(not(target_arch = "wasm32"))]
use thrum_render::contribution::{ExtentResizeJob, SecondaryResize};
use thrum_render::{
    atmosphere::EnvironmentProducts,
    binding,
    contribution::{
        AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, ContributionFrame, ContributionPasses,
        EffectAccess, EffectCadence, EffectGraph, QualityError, QualityInvalidation, QualityKnob,
        QualitySettings, SceneContribution, SceneDrawStage, SceneSurface,
    },
    graph::{AccessKind, ResourceDescriptor, ResourceScope},
    memory::MemoryHeld,
    runtime::{ComputePipeline, DeviceSite, FrameError, RenderPipeline},
    timing::{ContributedPass, PassOwners},
};

use super::{Falling, Shared};

pub(super) const PASS: &str = "falling rain";
pub(super) const SHAFTS_PASS: &str = "fog sun shafts";
pub(super) const SHAFTS_BLUR_PASS: &str = "fog shaft blur";
/// The name of the control by which fewer drops/particles fall on a device that cannot keep up.
const DROPS: &str = "rain.drops_percent";

/// Default half-resolution shaft buffer capacity when a surface has no declared `render_capacity`.
const DEFAULT_SHAFT_EXTENT: [u32; 2] = [960, 540];
const SHAFT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const SHAFT_RAW_OWNER: u64 = 0x7261_696e_0001;
const SHAFT_BLUR_OWNER: u64 = 0x7261_696e_0002;

/// Rain boxes (0..2) and splashes/eave-drips (3).
pub(super) const MOST: [u32; 4] = [14_000, 16_000, 16_000, 6_000];
pub(super) const FIRST: [u32; 4] = [0, 16_384, 32_768, 49_152];
pub(super) const VEIL: u32 = 65_536;

/// Snow boxes (0..2) and wind-blown ground spindrift (3).
pub(super) const SNOW_FIRST: [u32; 4] = [65_537, 81_921, 98_305, 114_689];
pub(super) const SNOW_MOST: [u32; 4] = [8_500, 10_000, 10_000, 1_500];

/// Wind-driven saltating sand & airborne dust streaks.
pub(super) const SAND_FIRST: u32 = 118_785;
pub(super) const SAND_MOST: u32 = 2_400;

/// Wind-blown tumbling forest leaves.
pub(super) const LEAVES_FIRST: u32 = 126_977;
pub(super) const LEAVES_MOST: u32 = 1_600;

/// Procedural branching cloud-to-ground lightning bolt segments.
pub(super) const BOLT_FIRST: u32 = 131_073;
pub(super) const BOLT_SEGMENTS: u32 = 128;

pub(super) const FLAG_VEIL: u8 = 1 << 0;
pub(super) const FLAG_RAIN: u8 = 1 << 1;
pub(super) const FLAG_SNOW: u8 = 1 << 2;
pub(super) const FLAG_SPINDRIFT: u8 = 1 << 3;
pub(super) const FLAG_SAND: u8 = 1 << 4;
pub(super) const FLAG_LEAVES: u8 = 1 << 5;
pub(super) const FLAG_BOLT: u8 = 1 << 6;
pub(super) const FLAG_SHAFTS: u8 = 1 << 7;

#[derive(Clone, Copy, Default)]
pub(super) struct ActiveDraws {
    flags: u8,
    tier_percent: u32,
}

impl ActiveDraws {
    pub(super) const fn has(self, flag: u8) -> bool {
        (self.flags & flag) != 0
    }
}

/// Decide which airborne weather sub-passes should run for a uniform record.
pub(super) fn active_draws(falling: &Falling) -> ActiveDraws {
    let wind_speed = falling.wind_meta[0].hypot(falling.wind_meta[1]);
    let rain = falling.goes[3] > 0.002;
    let snow = falling.snow_goes[3] > 0.002;
    let spindrift = (falling.medium[2] > 0.35 && wind_speed > 7.5)
        || (falling.snow_goes[3] > 0.35 && wind_speed > 8.5);
    let fog = falling.medium[0] > 0.005;
    let dust = falling.medium[1] > 0.01;
    let leaves = falling.medium[3] > 0.02;
    let flash = falling.bolt[3] > super::BOLT_MIN_INTENSITY;
    let bolt = flash && falling.bolt_meta[1] != 0;
    let veil = rain || snow || fog || dust || flash;
    let shafts = fog && (falling.goes[3] + falling.snow_goes[3]) < 0.55;
    let tier_percent = falling.bolt_meta[3].clamp(10, 100);
    let mut flags = 0_u8;
    if veil {
        flags |= FLAG_VEIL;
    }
    if rain {
        flags |= FLAG_RAIN;
    }
    if snow {
        flags |= FLAG_SNOW;
    }
    if spindrift {
        flags |= FLAG_SPINDRIFT;
    }
    if dust {
        flags |= FLAG_SAND;
    }
    if leaves {
        flags |= FLAG_LEAVES;
    }
    if bolt {
        flags |= FLAG_BOLT;
    }
    if shafts {
        flags |= FLAG_SHAFTS;
    }
    ActiveDraws {
        flags,
        tier_percent,
    }
}

/// Half-resolution extent covering a render extent (rounded up, minimum 1x1).
fn shaft_extent([width, height]: [u32; 2]) -> [u32; 2] {
    [width.div_ceil(2).max(1), height.div_ceil(2).max(1)]
}

pub(super) struct Drawer {
    shared: Shared,
    quality: QualitySettings,
    gpu: Option<Gpu>,
    active: ActiveDraws,
}

enum ShaftTrace {
    Compute {
        pipeline: ComputePipeline,
        environment: EnvironmentProducts,
        #[cfg(not(target_arch = "wasm32"))]
        layout: wgpu::BindGroupLayout,
        group: wgpu::BindGroup,
    },
    LitRender {
        pipeline: RenderPipeline,
        #[cfg(not(target_arch = "wasm32"))]
        layout: wgpu::BindGroupLayout,
        group: wgpu::BindGroup,
    },
}

impl ShaftTrace {
    const fn is_compute(&self) -> bool {
        matches!(self, Self::Compute { .. })
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn layout(&self) -> &wgpu::BindGroupLayout {
        match self {
            Self::Compute { layout, .. } | Self::LitRender { layout, .. } => layout,
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn set_group(&mut self, next: wgpu::BindGroup) {
        match self {
            Self::Compute { group, .. } | Self::LitRender { group, .. } => *group = next,
        }
    }
}

/// What a device holds.
struct Gpu {
    #[cfg(not(target_arch = "wasm32"))]
    device: DeviceSite,
    queue: wgpu::Queue,
    pipeline: RenderPipeline,
    falling: wgpu::Buffer,
    #[cfg(not(target_arch = "wasm32"))]
    main_layout: wgpu::BindGroupLayout,
    main_group: wgpu::BindGroup,
    shaft_extent: [u32; 2],
    shaft_raw: wgpu::Texture,
    shaft_blur: wgpu::Texture,
    shaft_trace: ShaftTrace,
    blur_pipeline: ComputePipeline,
    #[cfg(not(target_arch = "wasm32"))]
    blur_layout: wgpu::BindGroupLayout,
    blur_group: wgpu::BindGroup,
}

fn shafts_pass_decl(compute: bool) -> AfterOpaquePass {
    AfterOpaquePass {
        name: SHAFTS_PASS.into(),
        kind: if compute {
            AfterOpaqueKind::Compute
        } else {
            AfterOpaqueKind::LitRender
        },
        cadence: if compute {
            EffectCadence::Skippable
        } else {
            EffectCadence::EveryFrame
        },
        accesses: Vec::new(),
        depth: true,
        write_depth: false,
        refraction: false,
        images: AfterOpaqueImages::None,
    }
}

fn blur_pass_decl() -> AfterOpaquePass {
    AfterOpaquePass {
        name: SHAFTS_BLUR_PASS.into(),
        kind: AfterOpaqueKind::Compute,
        cadence: EffectCadence::Skippable,
        accesses: Vec::new(),
        depth: false,
        write_depth: false,
        refraction: false,
        images: AfterOpaqueImages::None,
    }
}

fn main_pass_decl() -> AfterOpaquePass {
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

fn build_effect_graph(
    shaft_raw: &ResourceDescriptor,
    shaft_blur: &ResourceDescriptor,
    compute_shafts: bool,
) -> EffectGraph {
    let mut graph = EffectGraph {
        late_sun_visibility: true,
        ..EffectGraph::default()
    };
    let raw_id = graph.resources.len();
    graph.resources.push((
        shaft_raw.clone(),
        ResourceScope::Persistent {
            owner: SHAFT_RAW_OWNER,
            epoch: 0,
            initialized: false,
        },
    ));
    let blur_id = graph.resources.len();
    graph.resources.push((
        shaft_blur.clone(),
        ResourceScope::Persistent {
            owner: SHAFT_BLUR_OWNER,
            epoch: 0,
            initialized: false,
        },
    ));

    let access = |resource, kind| EffectAccess {
        resource,
        range: 0..1,
        kind,
        view: Some(wgpu::TextureViewDimension::D2),
        history: None,
    };

    let mut trace = shafts_pass_decl(compute_shafts);
    trace
        .accesses
        .push(access(raw_id, AccessKind::StorageWrite));

    let mut blur = blur_pass_decl();
    blur.accesses.push(access(raw_id, AccessKind::SampledRead));
    blur.accesses
        .push(access(blur_id, AccessKind::StorageWrite));

    let mut main = main_pass_decl();
    main.accesses.push(access(blur_id, AccessKind::SampledRead));

    graph.after_opaque = vec![trace, blur, main];
    graph
}

impl Gpu {
    fn effect_graph(&self) -> EffectGraph {
        build_effect_graph(
            &ResourceDescriptor::of_texture(&self.shaft_raw),
            &ResourceDescriptor::of_texture(&self.shaft_blur),
            self.shaft_trace.is_compute(),
        )
    }
}

fn create_shaft_texture(
    device: &DeviceSite,
    label: &str,
    [width, height]: [u32; 2],
) -> (wgpu::Texture, wgpu::TextureView) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: SHAFT_FORMAT,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    (texture, view)
}

fn bind_shaft_groups(
    device: &DeviceSite,
    falling: &wgpu::Buffer,
    raw_view: &wgpu::TextureView,
    blur_view: &wgpu::TextureView,
    trace_layout: &wgpu::BindGroupLayout,
    blur_layout: &wgpu::BindGroupLayout,
    main_layout: &wgpu::BindGroupLayout,
) -> (wgpu::BindGroup, wgpu::BindGroup, wgpu::BindGroup) {
    let trace_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(SHAFTS_PASS),
        layout: trace_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: falling.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(raw_view),
            },
        ],
    });
    let blur_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(SHAFTS_BLUR_PASS),
        layout: blur_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(raw_view),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(blur_view),
            },
        ],
    });
    let main_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(PASS),
        layout: main_layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: falling.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(blur_view),
            },
        ],
    });
    (trace_group, blur_group, main_group)
}

/// Shared WGSL `Falling` + `Lamp` structs for the standalone shaft compute shader.
const FALLING_RECORD_WGSL: &str = "
struct Lamp { at_reach: vec4<f32>, light_outer: vec4<f32>, toward_inner: vec4<f32> }
struct Falling {
    goes: vec4<f32>,
    snow_goes: vec4<f32>,
    boxes: array<vec4<f32>, 3>,
    snow_boxes: array<vec4<f32>, 3>,
    laps: vec4<u32>,
    snow_laps: vec4<u32>,
    air: vec4<f32>,
    medium: vec4<f32>,
    wind_meta: vec4<f32>,
    bolt: vec4<f32>,
    bolt_meta: vec4<u32>,
    lamps: array<Lamp, 8>,
}
";

const VIEW_RECORD_WGSL: &str = "
struct ViewRecord {
    view_proj: mat4x4<f32>,
    previous_view_proj: mat4x4<f32>,
    camera_xyz_time: vec4<f32>,
    pre_exposure_inv_exposure_jitter: vec4<f32>,
    unjittered_view_proj: mat4x4<f32>,
    mip_bias: f32,
    jitter_phase: u32,
    hand: f32,
    padding: u32,
}
struct ViewAuxRecord {
    inverse_view_proj: mat4x4<f32>,
    viewport_inv_viewport: vec4<f32>,
    near_far: vec4<f32>,
    time: vec4<f32>,
    flags: vec4<u32>,
    subrectangle: vec4<f32>,
}
@group(0) @binding(0) var<uniform> view: ViewRecord;
@group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;
";

/// The main airborne weather shader. The `lent` part is the scene's own.
pub(super) fn source(lent: &str) -> String {
    [
        lent,
        include_str!("particles.wgsl"),
        include_str!("veil_bolt.wgsl"),
    ]
    .join("\n")
}

/// Half-resolution sun-shaft compute shader used when `shadows` is visible in `COMPUTE`.
pub(super) fn shafts_compute_source(
    sun_visibility: &str,
    environment_group2: &str,
    has_cloud: bool,
) -> String {
    let cloud_fn = if has_cloud {
        "fn shaft_cloud(at: vec3<f32>) -> f32 { return cloud_factor(at); }"
    } else {
        "fn shaft_cloud(_at: vec3<f32>) -> f32 { return 1.0; }"
    };
    let adapter = format!(
        "
@group(1) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(0) var<uniform> falls: Falling;
@group(3) @binding(1) var shaft_out: texture_storage_2d<rgba16float, write>;
fn shaft_sun_dir() -> vec3<f32> {{ return environment_sun_direction(); }}
fn shaft_sun_irradiance(at: vec3<f32>) -> vec3<f32> {{ return sun_irradiance(at); }}
{cloud_fn}
fn shaft_point_seen(at: vec3<f32>) -> f32 {{ return point_sun_visibility(at); }}
fn shaft_storage_scale() -> f32 {{ return environment_storage_scale(); }}
"
    );
    let entry = "
@compute @workgroup_size(8, 8)
fn fog_shafts_compute(@builtin(global_invocation_id) gid: vec3<u32>) {
    let full_dim = max(vec2<u32>(view_aux.viewport_inv_viewport.xy), vec2(1u));
    let half_dim = min((full_dim + vec2(1u)) >> vec2(1u), textureDimensions(shaft_out));
    if any(gid.xy >= half_dim) { return; }
    textureStore(shaft_out, vec2<i32>(gid.xy), trace_sun_shafts(gid.xy, full_dim));
}
";
    [
        VIEW_RECORD_WGSL,
        sun_visibility,
        environment_group2,
        FALLING_RECORD_WGSL,
        &adapter,
        include_str!("shafts.wgsl"),
        entry,
    ]
    .join("\n")
}

/// Half-resolution sun-shaft fragment fallback shader used when `shadows` is `FRAGMENT`-only.
pub(super) fn shafts_render_source(lent: &str) -> String {
    let adapter = "
@group(2) @binding(0) var scene_depth: texture_depth_2d;
@group(3) @binding(0) var<uniform> falls: Falling;
@group(3) @binding(1) var shaft_out: texture_storage_2d<rgba16float, write>;
fn shaft_sun_dir() -> vec3<f32> { return light.direction_to_light.xyz; }
fn shaft_sun_irradiance(at: vec3<f32>) -> vec3<f32> { return sun_irradiance(at); }
fn shaft_cloud(at: vec3<f32>) -> f32 { return late_cloud(at); }
fn shaft_point_seen(at: vec3<f32>) -> f32 { return late_point_seen(at); }
fn shaft_storage_scale() -> f32 { return scene_storage_scale(); }
";
    let entry = "
struct ShaftOutput {
    @location(0) colour: vec4<f32>,
    @location(1) motion: vec4<f32>,
    @location(2) reactive: vec4<f32>,
}

@vertex fn shaft_vertex(@builtin(vertex_index) vertex: u32) -> @builtin(position) vec4<f32> {
    // Cover the top-left half-resolution region [0..ceil(W/2), 0..ceil(H/2)] with a small odd-size margin.
    let x = select(-1.0, 0.05, (vertex & 1u) != 0u);
    let y = select(-0.05, 1.0, (vertex >> 1u) != 0u);
    return vec4(x, y, 0.5, 1.0);
}

@fragment fn fog_shafts_fragment(@builtin(position) clip: vec4<f32>) -> ShaftOutput {
    let hp = vec2<u32>(clip.xy);
    let full_dim = max(vec2<u32>(view_aux.viewport_inv_viewport.xy), vec2(1u));
    let half_dim = min((full_dim + vec2(1u)) >> vec2(1u), textureDimensions(shaft_out));
    if any(hp >= half_dim) { discard; }
    textureStore(shaft_out, vec2<i32>(hp), trace_sun_shafts(hp, full_dim));
    return ShaftOutput(vec4(0.0), vec4(0.0), vec4(0.0));
}
";
    [
        lent,
        FALLING_RECORD_WGSL,
        adapter,
        include_str!("shafts.wgsl"),
        entry,
    ]
    .join("\n")
}

/// Single-dispatch LDS separable 7x7 depth-aware bilateral blur shader.
pub(super) fn shafts_blur_source() -> &'static str {
    include_str!("shafts_blur.wgsl")
}

fn prepare_main_pipeline(
    surface: &SceneSurface<'_>,
    light: &str,
) -> (wgpu::BindGroupLayout, RenderPipeline) {
    let device = surface.device;
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(PASS),
        entries: &[
            binding::uniform(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                size_of::<Falling>() as u64,
            ),
            binding::texture(
                1,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D2,
            ),
        ],
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(PASS),
        source: wgpu::ShaderSource::Wgsl(source(light).into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(PASS),
        bind_group_layouts: &[
            Some(surface.view_layout),
            Some(surface.light_layout),
            Some(&main_pass_decl().input_layout(device)),
            Some(&layout),
        ],
        immediate_size: 0,
    });
    let [colour, motion, reactive] = surface.color_formats;
    let over = |format, write_mask| {
        Some(wgpu::ColorTargetState {
            format,
            blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
            write_mask,
        })
    };
    let pipeline = device.render(&wgpu::RenderPipelineDescriptor {
        label: Some(PASS),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("drop_vertex"),
            buffers: &[],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleStrip,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("drop_fragment"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            targets: &[
                over(colour, wgpu::ColorWrites::COLOR),
                // What is behind airborne particles keeps the motion it has.
                over(motion, wgpu::ColorWrites::empty()),
                over(reactive, wgpu::ColorWrites::ALL),
            ],
        }),
        multiview_mask: None,
        cache: None,
    });
    (layout.into_raw(), pipeline)
}

fn prepare_blur_pipeline(surface: &SceneSurface<'_>) -> (wgpu::BindGroupLayout, ComputePipeline) {
    let device = surface.device;
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some(SHAFTS_BLUR_PASS),
        entries: &[
            binding::texture(
                0,
                wgpu::ShaderStages::COMPUTE,
                wgpu::TextureSampleType::Float { filterable: false },
                wgpu::TextureViewDimension::D2,
            ),
            binding::storage_texture(
                1,
                wgpu::ShaderStages::COMPUTE,
                wgpu::StorageTextureAccess::WriteOnly,
                SHAFT_FORMAT,
                wgpu::TextureViewDimension::D2,
            ),
        ],
    });
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(SHAFTS_BLUR_PASS),
        source: wgpu::ShaderSource::Wgsl(shafts_blur_source().into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(SHAFTS_BLUR_PASS),
        bind_group_layouts: &[
            Some(surface.view_layout),
            Some(&blur_pass_decl().input_layout(device)),
            Some(&layout),
        ],
        immediate_size: 0,
    });
    let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
        label: Some(SHAFTS_BLUR_PASS),
        layout: Some(&pipeline_layout),
        module: &module,
        entry_point: Some("fog_shafts_blur"),
        compilation_options: wgpu::PipelineCompilationOptions::default(),
        cache: None,
    });
    (layout.into_raw(), pipeline)
}

fn prepare_shaft_trace(
    surface: &SceneSurface<'_>,
    light: &str,
    falling: &wgpu::Buffer,
    raw_view: &wgpu::TextureView,
    blur_view: &wgpu::TextureView,
    blur_layout: &wgpu::BindGroupLayout,
    main_layout: &wgpu::BindGroupLayout,
) -> (ShaftTrace, wgpu::BindGroup, wgpu::BindGroup) {
    let device = surface.device;
    let has_shadow = surface.shadow.is_some();
    let shadows_in_compute = !has_shadow
        || (surface.view_entries.iter().any(|entry| {
            entry.binding == 2 && entry.visibility.contains(wgpu::ShaderStages::COMPUTE)
        }) && surface.view_entries.iter().any(|entry| {
            entry.binding == 3 && entry.visibility.contains(wgpu::ShaderStages::COMPUTE)
        }));
    let compute_env = shadows_in_compute
        .then(|| surface.environment_products_with_cloud())
        .flatten();

    if let Some(environment) = compute_env {
        let trace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SHAFTS_PASS),
            entries: &[
                binding::uniform(0, wgpu::ShaderStages::COMPUTE, size_of::<Falling>() as u64),
                binding::storage_texture(
                    1,
                    wgpu::ShaderStages::COMPUTE,
                    wgpu::StorageTextureAccess::WriteOnly,
                    SHAFT_FORMAT,
                    wgpu::TextureViewDimension::D2,
                ),
            ],
        });
        let src = shafts_compute_source(
            surface.point_sun_visibility_shader(has_shadow),
            &environment.shader_source_in(2),
            surface.sun_optical_depth,
        );
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(SHAFTS_PASS),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(SHAFTS_PASS),
            bind_group_layouts: &[
                Some(surface.view_layout),
                Some(&shafts_pass_decl(true).input_layout(device)),
                Some(&environment.layout),
                Some(&trace_layout),
            ],
            immediate_size: 0,
        });
        let pipeline = device.compute(&wgpu::ComputePipelineDescriptor {
            label: Some(SHAFTS_PASS),
            layout: Some(&pipeline_layout),
            module: &module,
            entry_point: Some("fog_shafts_compute"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let (trace_group, blur_group, main_group) = bind_shaft_groups(
            device,
            falling,
            raw_view,
            blur_view,
            &trace_layout,
            blur_layout,
            main_layout,
        );
        (
            ShaftTrace::Compute {
                pipeline,
                environment,
                #[cfg(not(target_arch = "wasm32"))]
                layout: trace_layout.into_raw(),
                group: trace_group,
            },
            blur_group,
            main_group,
        )
    } else {
        let trace_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some(SHAFTS_PASS),
            entries: &[
                binding::uniform(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    size_of::<Falling>() as u64,
                ),
                binding::storage_texture(
                    1,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::StorageTextureAccess::WriteOnly,
                    SHAFT_FORMAT,
                    wgpu::TextureViewDimension::D2,
                ),
            ],
        });
        let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(SHAFTS_PASS),
            source: wgpu::ShaderSource::Wgsl(shafts_render_source(light).into()),
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some(SHAFTS_PASS),
            bind_group_layouts: &[
                Some(surface.view_layout),
                Some(surface.light_layout),
                Some(&shafts_pass_decl(false).input_layout(device)),
                Some(&trace_layout),
            ],
            immediate_size: 0,
        });
        let [colour, motion, reactive] = surface.color_formats;
        let no_write = |format| {
            Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::empty(),
            })
        };
        let pipeline = device.render(&wgpu::RenderPipelineDescriptor {
            label: Some(SHAFTS_PASS),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: Some("shaft_vertex"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..wgpu::PrimitiveState::default()
            },
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: Some("fog_shafts_fragment"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                targets: &[no_write(colour), no_write(motion), no_write(reactive)],
            }),
            multiview_mask: None,
            cache: None,
        });
        let (trace_group, blur_group, main_group) = bind_shaft_groups(
            device,
            falling,
            raw_view,
            blur_view,
            &trace_layout,
            blur_layout,
            main_layout,
        );
        (
            ShaftTrace::LitRender {
                pipeline,
                #[cfg(not(target_arch = "wasm32"))]
                layout: trace_layout.into_raw(),
                group: trace_group,
            },
            blur_group,
            main_group,
        )
    }
}

impl Drawer {
    pub(super) fn new(shared: Shared) -> Self {
        Self {
            shared,
            quality: QualitySettings::new(vec![QualityKnob {
                name: DROPS.into(),
                effect: "Parts of a hundred of the weather particles and splashes that are drawn",
                value: 100,
                range: 10..=100,
                invalidation: QualityInvalidation::None,
                governor_steps: Some([100, 60, 30]),
            }])
            .expect("one control inside its range"),
            gpu: None,
            active: ActiveDraws::default(),
        }
    }

    fn prepare(surface: &SceneSurface<'_>) -> Result<Gpu, FrameError> {
        let device = surface.device;
        let light = surface.late_light_source().ok_or(FrameError::InvalidState(
            "airborne weather needs a scene with a sky",
        ))?;
        let falling = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(PASS),
            size: size_of::<Falling>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let extent = surface
            .render_capacity
            .map_or(DEFAULT_SHAFT_EXTENT, shaft_extent);
        let (shaft_raw, raw_view) = create_shaft_texture(device, SHAFTS_PASS, extent);
        let (shaft_blur, blur_view) = create_shaft_texture(device, SHAFTS_BLUR_PASS, extent);
        let (main_layout, pipeline) = prepare_main_pipeline(surface, &light);
        let (blur_layout, blur_pipeline) = prepare_blur_pipeline(surface);
        let (shaft_trace, blur_group, main_group) = prepare_shaft_trace(
            surface,
            &light,
            &falling,
            &raw_view,
            &blur_view,
            &blur_layout,
            &main_layout,
        );
        Ok(Gpu {
            #[cfg(not(target_arch = "wasm32"))]
            device: device.clone(),
            queue: surface.queue.clone(),
            pipeline,
            falling,
            #[cfg(not(target_arch = "wasm32"))]
            main_layout,
            main_group,
            shaft_extent: extent,
            shaft_raw,
            shaft_blur,
            shaft_trace,
            blur_pipeline,
            #[cfg(not(target_arch = "wasm32"))]
            blur_layout,
            blur_group,
        })
    }
}

impl SceneContribution for Drawer {
    fn pass_owners(&self, pass: ContributedPass) -> PassOwners {
        match pass {
            ContributedPass::Upload | ContributedPass::AfterOpaque(_) => {
                PassOwners::system("weather")
            }
            _ => PassOwners::none(),
        }
    }

    fn passes(&self) -> ContributionPasses {
        ContributionPasses {
            upload: true,
            compute: false,
        }
    }

    fn draw_stages(&self) -> Vec<SceneDrawStage> {
        Vec::new()
    }

    fn effect_graph(&self) -> EffectGraph {
        if let Some(gpu) = &self.gpu {
            gpu.effect_graph()
        } else {
            EffectGraph {
                late_sun_visibility: true,
                after_opaque: vec![main_pass_decl()],
                ..EffectGraph::default()
            }
        }
    }

    fn needs_render_capacity(&self, extent: [u32; 2]) -> bool {
        let needed = shaft_extent(extent);
        self.gpu
            .as_ref()
            .is_some_and(|gpu| needed[0] > gpu.shaft_extent[0] || needed[1] > gpu.shaft_extent[1])
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn extent_resize_job(
        &self,
        extent: [u32; 2],
        _resize_secondary: bool,
    ) -> Result<Option<ExtentResizeJob>, FrameError> {
        let Some(gpu) = &self.gpu else {
            return Ok(None);
        };
        let needed = shaft_extent(extent);
        if needed[0] <= gpu.shaft_extent[0] && needed[1] <= gpu.shaft_extent[1] {
            return Ok(None);
        }
        let next_extent = [
            needed[0].max(gpu.shaft_extent[0]),
            needed[1].max(gpu.shaft_extent[1]),
        ];
        let device = gpu.device.clone();
        let falling = gpu.falling.clone();
        let trace_layout = gpu.shaft_trace.layout().clone();
        let blur_layout = gpu.blur_layout.clone();
        let main_layout = gpu.main_layout.clone();
        let compute_shafts = gpu.shaft_trace.is_compute();
        Ok(Some(Box::new(move |_| {
            let (shaft_raw, raw_view) = create_shaft_texture(&device, SHAFTS_PASS, next_extent);
            let (shaft_blur, blur_view) =
                create_shaft_texture(&device, SHAFTS_BLUR_PASS, next_extent);
            let (trace_group, blur_group, main_group) = bind_shaft_groups(
                &device,
                &falling,
                &raw_view,
                &blur_view,
                &trace_layout,
                &blur_layout,
                &main_layout,
            );
            let graph = build_effect_graph(
                &ResourceDescriptor::of_texture(&shaft_raw),
                &ResourceDescriptor::of_texture(&shaft_blur),
                compute_shafts,
            );
            Ok(SecondaryResize::new(graph, move |drawer: &mut Self| {
                if let Some(gpu) = &mut drawer.gpu {
                    gpu.shaft_extent = next_extent;
                    gpu.shaft_raw = shaft_raw;
                    gpu.shaft_blur = shaft_blur;
                    gpu.shaft_trace.set_group(trace_group);
                    gpu.blur_group = blur_group;
                    gpu.main_group = main_group;
                }
            }))
        })))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        true
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<thrum_render::contribution::ContributionCandidate, FrameError> {
        let gpu = Self::prepare(surface)?;
        let graph = gpu.effect_graph();
        Ok(thrum_render::contribution::ContributionCandidate::new(
            self.passes(),
            graph,
            move |drawer: &mut Self| drawer.gpu = Some(gpu),
        ))
    }

    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.gpu = Some(Self::prepare(surface)?);
        Ok(())
    }

    fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        let falling = *self.shared.lock().unwrap_or_else(PoisonError::into_inner);
        self.active = if let Some(mut falling) = falling {
            let mut active = active_draws(&falling);
            let sun_up = frame
                .environment
                .is_none_or(|env| env.surface_sun.toward_sun[1] > -0.015);
            if !sun_up {
                active.flags &= !FLAG_SHAFTS;
            }
            if let Some(gpu) = &self.gpu {
                #[expect(clippy::cast_precision_loss, reason = "a picture's height in pixels")]
                let pixel = 1.0 / frame.render_extent[1].max(1) as f32;
                falling.air[3] = pixel;
                gpu.queue
                    .write_buffer(&gpu.falling, 0, bytemuck::bytes_of(&falling));
            }
            active
        } else {
            ActiveDraws::default()
        };
    }

    fn after_opaque_runs(&self, index: usize, _: &ContributionFrame) -> bool {
        match index {
            0 | 1 => self.active.has(FLAG_SHAFTS),
            _ => self.active.flags != 0,
        }
    }

    fn encode_after_opaque(
        &mut self,
        index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        if !self.active.has(FLAG_SHAFTS) {
            return;
        }
        let [hw, hh] = shaft_extent(frame.render_extent);
        let gx = hw.min(gpu.shaft_extent[0]).div_ceil(8);
        let gy = hh.min(gpu.shaft_extent[1]).div_ceil(8);
        match index {
            0 => {
                if let ShaftTrace::Compute {
                    pipeline,
                    environment,
                    group,
                    ..
                } = &gpu.shaft_trace
                    && let Some(env_group) = environment.group(frame.exposure_side)
                {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(2, env_group, &[]);
                    pass.set_bind_group(3, group, &[]);
                    pass.dispatch_workgroups(gx, gy, 1);
                }
            }
            1 => {
                pass.set_pipeline(&gpu.blur_pipeline);
                pass.set_bind_group(2, &gpu.blur_group, &[]);
                pass.dispatch_workgroups(gx, gy, 1);
            }
            _ => {}
        }
    }

    fn draw_after_opaque(
        &self,
        index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        _: &ContributionFrame,
    ) {
        let Some(gpu) = &self.gpu else {
            return;
        };
        if index == 0 {
            if self.active.has(FLAG_SHAFTS)
                && let ShaftTrace::LitRender {
                    pipeline, group, ..
                } = &gpu.shaft_trace
            {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(3, group, &[]);
                pass.draw(0..4, 0..1);
            }
            return;
        }
        let a = self.active;
        pass.set_pipeline(&gpu.pipeline);
        pass.set_bind_group(3, &gpu.main_group, &[]);
        // Draw far volumetric veil first, then bolts, then near airborne particles over it.
        if a.has(FLAG_VEIL) {
            pass.draw(0..4, VEIL..VEIL + 1);
        }
        if a.has(FLAG_BOLT) {
            pass.draw(0..4, BOLT_FIRST..BOLT_FIRST + BOLT_SEGMENTS);
        }
        let share = (self.quality.knobs()[0].value * a.tier_percent / 100).clamp(10, 100);
        if a.has(FLAG_RAIN) {
            for (first, most) in FIRST.into_iter().zip(MOST) {
                pass.draw(0..4, first..first + most * share / 100);
            }
        }
        if a.has(FLAG_SNOW) {
            for index in 0..3 {
                let first = SNOW_FIRST[index];
                let count = SNOW_MOST[index] * share / 100;
                pass.draw(0..4, first..first + count);
            }
        }
        if a.has(FLAG_SPINDRIFT) {
            let count = SNOW_MOST[3] * share / 100;
            pass.draw(0..4, SNOW_FIRST[3]..SNOW_FIRST[3] + count);
        }
        if a.has(FLAG_SAND) {
            let count = SAND_MOST * share / 100;
            pass.draw(0..4, SAND_FIRST..SAND_FIRST + count);
        }
        if a.has(FLAG_LEAVES) {
            let count = LEAVES_MOST * share / 100;
            pass.draw(0..4, LEAVES_FIRST..LEAVES_FIRST + count);
        }
    }

    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.quality.knobs().to_vec()
    }

    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        self.quality.set(name, value)
    }

    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        self.quality.commit()
    }

    fn memory(&self) -> Vec<MemoryHeld> {
        let mut parts = Vec::new();
        if let Some(gpu) = &self.gpu {
            let shaft_bytes = u64::from(gpu.shaft_extent[0]) * u64::from(gpu.shaft_extent[1]) * 8;
            parts.push((PASS.into(), gpu.falling.size()));
            parts.push((SHAFTS_PASS.into(), shaft_bytes));
            parts.push((SHAFTS_BLUR_PASS.into(), shaft_bytes));
        }
        vec![MemoryHeld {
            owner: "weather".into(),
            parts,
            missing: None,
        }]
    }
}
