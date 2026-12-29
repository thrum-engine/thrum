//! Chart records and the shader declarations that write and sample them.

use crate::{render_config::CloudVariant, shaders::wgsl};

// Store physical radiance with headroom for the bright sky near the Sun.
// Decode before the BRDF and exposure, just as for the clear-sky encoding.
const GAIN: f32 = 32.0;
pub(crate) use crate::light_group::{
    CHART_LIGHTING as CHART_LIGHTING_BINDING, REFLECTION_TAGS as REFLECTION_TAGS_BINDING,
};
pub(crate) const REFLECTION_TAGS_BYTES: u64 = size_of::<ReflectionTags>() as u64;

#[repr(C, align(16))]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ChartLighting {
    pub(crate) mode: u32,
    pub(crate) cloudy: u32,
    pub(crate) haze: f32,
    pub(crate) classifications: u32,
}

#[repr(C, align(16))]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct ReflectionTags {
    pub(crate) tags: [[u32; 4]; 2],
}

pub(crate) const CHART_LIGHTING_BYTES: u64 = size_of::<ChartLighting>() as u64;

pub(crate) use crate::render_config::Lighting;

pub(crate) fn chart_overlay_source(haze: bool, cloud: CloudVariant) -> String {
    let mut source = format!(
        "{}\n{}\n{}",
        wgsl!("atmosphere/chart_lighting.wgsl"),
        include_str!("chart_overlay_classify.wgsl"),
        include_str!("chart_overlay.wgsl"),
    );
    if haze {
        use std::fmt::Write;
        write!(
            source,
            "\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
            wgsl!(@lighting_constants),
            wgsl!("atmosphere/storage.wgsl"),
            wgsl!("atmosphere/geometry.wgsl"),
            wgsl!("atmosphere/common.wgsl"),
            wgsl!("directional_light.wgsl"),
            include_str!("chart_overlay_meter.wgsl"),
            include_str!("chart_haze.wgsl"),
            include_str!("overlay.wgsl"),
        )
        .expect("append chart haze shader");
        source.push_str("\n@group(0) @binding(6) var<uniform> overlay_sun: DirectionalLight;\n");
        source.push_str("fn overlay_open_sun() -> f32 { return dot(overlay_sun.irradiance.rgb, REC709_LUMA) * max(overlay_sun.direction_to_light.y, 0.0); }\n");
        append_cloud_factor(&mut source, cloud, "live_atmosphere");
    }
    source
}

fn append_cloud_factor(source: &mut String, cloud: CloudVariant, observer: &str) {
    if cloud.present() {
        use std::fmt::Write;
        source.push_str(&cloud.sampling_source_for(0, observer));
        writeln!(source, "fn overlay_sun_factor() -> f32 {{ return cloud_factor({observer}.camera_altitude.xyz); }}")
            .expect("append cloud factor");
    } else {
        source.push_str("\nfn overlay_sun_factor() -> f32 { return 1.0; }\n");
    }
}

pub(crate) use crate::render_config::ChartBindings;

/// Small records of the light group whose buffers are storage too, in the order that a stage short of
/// uniform slots reads them from there.
pub(crate) const LENT: [u32; 3] = [
    crate::light_group::SUN_PATH_MAPPING,
    crate::light_group::REFLECTION_EXPOSURE,
    crate::light_group::GROUND_BAND_MAPPING,
];

impl ChartBindings {
    /// Ground weather adds a band texture and mapping to the light group. Its readers
    /// lend the chart records as storage, whose usage they already carry, so the group
    /// stays inside WebGPU's portable uniform budget.
    pub(crate) fn for_ground(ground: bool) -> Self {
        if ground { Self::Storage } else { Self::Uniform }
    }

    pub(crate) fn layout(self, visibility: wgpu::ShaderStages) -> [wgpu::BindGroupLayoutEntry; 2] {
        let ty = match self {
            Self::Uniform => wgpu::BufferBindingType::Uniform,
            Self::Storage | Self::Lent(_) => wgpu::BufferBindingType::Storage { read_only: true },
        };
        [
            (CHART_LIGHTING_BINDING, CHART_LIGHTING_BYTES),
            (REFLECTION_TAGS_BINDING, REFLECTION_TAGS_BYTES),
        ]
        .map(|(binding, bytes)| crate::binding::buffer(binding, visibility, ty, bytes))
    }

    fn lends(self, binding: u32) -> bool {
        matches!(self, Self::Lent(records) if LENT[..records].contains(&binding))
    }

    /// Moves the lent records of the light group's entries to storage.
    pub(crate) fn lend(self, entries: &mut [wgpu::BindGroupLayoutEntry]) {
        for entry in entries {
            if self.lends(entry.binding)
                && let wgpu::BindingType::Buffer { ty, .. } = &mut entry.ty
            {
                *ty = wgpu::BufferBindingType::Storage { read_only: true };
            }
        }
    }

    /// The address space that a light step declares a record of [`LENT`] in.
    pub(crate) fn space(self, binding: u32) -> &'static str {
        if self.lends(binding) {
            "storage, read"
        } else {
            "uniform"
        }
    }

    pub(crate) fn source(self, source: &str, group: u32) -> String {
        let address = match self {
            Self::Uniform => "uniform",
            Self::Storage | Self::Lent(_) => "storage, read",
        };
        with_reflection_gain(&format!(
            "{source}\n{}\n@group({group}) @binding({CHART_LIGHTING_BINDING}) var<{address}> chart_lighting: ChartLighting;\n@group({group}) @binding({REFLECTION_TAGS_BINDING}) var<{address}> reflection_tags: ReflectionTags;\n{}",
            wgsl!("atmosphere/chart_lighting.wgsl"),
            include_str!("chart_reflection_sample.wgsl"),
        ))
    }
}

pub(crate) fn reflection_source() -> String {
    let coordinates = super::reflection::programs::ReflectionCoordinates::REFERENCE;
    let integrate = "            let encoded = textureSampleLevel(reflection_sky,reflection_sampler,uv,0.0);\n            if !cloudy {\n                radiance += prepared.w * encoded;\n            } else {\n                radiance += vec4(prepared.w * overlay_radiance(direction,encoded,reflection_sampler) / OVERLAY_REFLECTION_GAIN,0.0);\n            }\n";
    with_reflection_gain(&format!(
        "{}\n{}\n{}\n{}
@group(0) @binding(6) var<uniform> overlay_flags: EnvironmentLight;
@group(0) @binding(7) var<uniform> overlay_chart: ChartLighting;
@group(0) @binding(8) var<storage, read_write> reflection_tags: ReflectionTags;
fn reflection_is_cloudy() -> bool {{
    return select(overlay_chart.cloudy != 0u, overlay_flags.sky_diffuse[2].w != 0.0, overlay_chart.mode == 0u);
}}
fn publish_reflection_encoding(mip: u32, cloudy: bool) {{
    reflection_tags.tags[mip / 4u][mip % 4u] = u32(cloudy);
}}
",
        super::reflection::programs::cube_source_with(coordinates, "", integrate),
        include_str!("overlay.wgsl"),
        wgsl!("environment_light.wgsl"),
        wgsl!("atmosphere/chart_lighting.wgsl"),
    ))
}

pub(crate) fn diffuse_source(haze: bool, cloud: CloudVariant) -> String {
    let diffuse = wgsl!(@diffuse_producer concat!(
        include_str!("diffuse_nodes.wgsl"),
        include_str!("overlay_diffuse.wgsl"),
        include_str!("overlay.wgsl"),
        include_str!("chart_overlay_meter.wgsl"),
        wgsl!("atmosphere/chart_lighting.wgsl"),
    ));
    if !haze {
        return format!(
            "{diffuse}\n{}\n{}\n{}",
            wgsl!(@lighting_constants),
            wgsl!("directional_light.wgsl"),
            include_str!("overlay_diffuse_no_haze.wgsl")
        );
    }
    let mut source = format!(
        "{diffuse}\n{}\n{}\n{}",
        wgsl!(@lighting_constants),
        wgsl!("directional_light.wgsl"),
        include_str!("overlay_haze.wgsl")
    );
    append_cloud_factor(&mut source, cloud, "atmosphere");
    source
}

pub(crate) fn with_reflection_gain(source: &str) -> String {
    format!("const OVERLAY_REFLECTION_GAIN: f32 = {GAIN:?};\n{source}")
}

pub(crate) fn reflection_product(lighting: Lighting) -> &'static str {
    if lighting == Lighting::Clear {
        wgsl!(@reflection_product
            "    let solar=atmosphere.sun_lux.w*atmosphere.colour_brightness.rgb;\n    let radiance=decode_sky_light(encoded,solar*seen_brightness(atmosphere,encoded.rgb/SKY_LUT_GAIN));\n    let light=decode_sky_light(encoded,solar);\n")
    } else {
        wgsl!(@reflection_product "    let solar=atmosphere.sun_lux.w*atmosphere.colour_brightness.rgb;\n    let radiance=sample_overlay_reflection(encoded,ray,level,solar*seen_brightness(atmosphere,encoded.rgb/SKY_LUT_GAIN));\n    let light=sample_overlay_reflection(encoded,ray,level,solar);\n")
    }
}

pub(crate) fn forward_environment(lighting: Lighting, ambient: bool) -> &'static str {
    match (lighting == Lighting::Clear, ambient) {
        (true, false) => wgsl!("synthetic_environment.wgsl"),
        (true, true) => wgsl!(@ambient_environment),
        (false, false) => {
            wgsl!(@environment_surface "    let environment=sample_overlay_reflection(encoded,ray,level,aerial_frame.sun_lux.w*aerial_frame.colour_brightness.rgb*seen_brightness(aerial_frame,encoded.rgb/SKY_LUT_GAIN));\n")
        }
        (false, true) => {
            wgsl!(@ambient_environment_terms "    let environment=sample_overlay_reflection(encoded,ray,level,aerial_frame.sun_lux.w*aerial_frame.colour_brightness.rgb*seen_brightness(aerial_frame,encoded.rgb/SKY_LUT_GAIN));\n")
        }
    }
}

pub(crate) fn aerial_source(lighting: Lighting) -> &'static str {
    if lighting == Lighting::OverlayAndHaze {
        wgsl!(@aerial_sample_and_decode "atmosphere/overlay_aerial_decode.wgsl")
    } else {
        wgsl!("synthetic_aerial.wgsl")
    }
}
