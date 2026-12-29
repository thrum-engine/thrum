//! The sample budgets, lookup dimensions and binaries of one reflection update.

use crate::shaders::wgsl;

pub(in crate::atmosphere) const CUBE_SIZE: u32 = 64;
pub(in crate::atmosphere) const MIP_COUNT: u32 = 7;
pub(in crate::atmosphere) const DFG_SIZE: u32 = 65;
// Mip zero's minimum-roughness lobe is narrower than a cube texel.
// Allocate the quadrature to the wider kernels that expose discrete taps
// against the high-contrast twilight horizon.
pub(super) const PREFILTER_COUNTS: [u32; MIP_COUNT as usize] = [8, 512, 1024, 512, 512, 512, 512];
pub(super) const PREFILTER_CAPACITY: u32 = 1024;
// Taps of the filtered chain. Level zero is the chain's source and keeps its own.
// The rough levels have few texels, so their taps cost little and hide the horizon best.
pub(super) const CHAIN_COUNTS: [u32; MIP_COUNT as usize] = [0, 96, 192, 256, 256, 512, 1024];
// Bilinear reads already spread past their texel, so read a little finer than the share.
pub(super) const CHAIN_LEVEL_BIAS: f32 = -0.5;
pub(super) const CUBE_TEXELS_PER_GROUP: u32 = 16;
pub(super) const DFG_WORKGROUP_EDGE: u32 = 8;
pub(super) const PREFILTER_WORKGROUP: u32 = 64;
pub(in crate::atmosphere) const DFG_SAMPLES: u32 = 1024;
pub(in crate::atmosphere) const SAMPLE_BYTES: u64 =
    (sample_count(PREFILTER_COUNTS) + sample_count(CHAIN_COUNTS)) as u64 * 16;

const fn sample_count(counts: [u32; MIP_COUNT as usize]) -> u32 {
    let mut total = 0;
    let mut mip = 0;
    while mip < counts.len() {
        assert!(counts[mip] <= PREFILTER_CAPACITY);
        total += counts[mip];
        mip += 1;
    }
    total
}

pub(in crate::atmosphere) const WORKGROUP_EDGE: u32 = 8;
pub(in crate::atmosphere) const FILTER_GROUP: u32 = 64;
/// Invocations that share a texel's taps, more where a level has fewer texels.
/// Each count divides the workgroup and leaves whole workgroups of texels a face.
pub(in crate::atmosphere) const LANES: [u32; MIP_COUNT as usize] = [64, 8, 8, 16, 64, 64, 64];
fn shader_constants() -> String {
    let mut source = format!(
        "const REFLECTION_SIZE:u32={CUBE_SIZE}u;\nconst REFLECTION_MIPS:u32={MIP_COUNT}u;\nconst DFG_SAMPLES:u32={DFG_SAMPLES}u;\nconst CUBE_TEXELS_PER_GROUP:u32={CUBE_TEXELS_PER_GROUP}u;\nconst PREFILTER_SPANS=array<vec2<u32>,{MIP_COUNT}>(\n"
    );
    push_spans(&mut source, 0, PREFILTER_COUNTS);
    source.push_str(");\n");
    source
}

fn chain_constants() -> String {
    let mut source = format!(
        "const REFLECTION_CHAIN_EDGE:u32={}u;\nconst REFLECTION_CHAIN_GROUP:u32={}u;\nconst CHAIN_LANES=array<u32,{MIP_COUNT}>({});\nconst CHAIN_LEVEL_BIAS:f32={CHAIN_LEVEL_BIAS:?};\nconst CHAIN_SPANS=array<vec2<u32>,{MIP_COUNT}>(\n",
        WORKGROUP_EDGE,
        FILTER_GROUP,
        LANES.map(|lanes| format!("{lanes}u")).join(","),
    );
    push_spans(&mut source, sample_count(PREFILTER_COUNTS), CHAIN_COUNTS);
    source.push_str(");\n");
    source
}

fn push_spans(source: &mut String, mut offset: u32, counts: [u32; MIP_COUNT as usize]) {
    use std::fmt::Write as _;
    for count in counts {
        writeln!(source, "vec2<u32>({offset}u,{count}u),").expect("write WGSL constants");
        offset += count;
    }
}

/// The sky chart source, the work shared by a texel's taps and the tap lookup.
#[derive(Clone, Copy)]
pub(in crate::atmosphere) struct ReflectionCoordinates {
    common: &'static str,
    setup: &'static str,
    tap: &'static str,
}

impl ReflectionCoordinates {
    pub(in crate::atmosphere) const REFERENCE: Self = Self {
        common: wgsl!("atmosphere/common.wgsl"),
        setup: "",
        tap: "            let uv=sky_uv(direction,atmosphere.sun_lux.xyz);\n",
    };

    const GOVERNED: Self = Self {
        // Preserve the byte identity of the Metal shader used by the route proofs.
        common: wgsl!(@atmosphere_common concat!(include_str!("../reflection_azimuth.wgsl"), "\n        ")),
        setup: "    let sun_phi = sun_azimuth(atmosphere.sun_lux.xyz);\n",
        tap: "            let uv=sky_uv(direction,sun_phi);\n",
    };
}

pub(crate) fn cube_source() -> String {
    cube_source_for(ReflectionCoordinates::REFERENCE)
}

pub(crate) fn governed_cube_source() -> String {
    cube_source_for(ReflectionCoordinates::GOVERNED)
}

fn cube_source_for(coordinates: ReflectionCoordinates) -> String {
    cube_source_with(
        coordinates,
        concat!(
            "fn reflection_is_cloudy() -> bool { return false; }\n",
            "fn publish_reflection_encoding(mip: u32, cloudy: bool) {}\n",
        ),
        "            radiance+=prepared.w*textureSampleLevel(reflection_sky,reflection_sampler,uv,0.0);\n",
    )
}

pub(in crate::atmosphere) fn cube_source_with(
    coordinates: ReflectionCoordinates,
    encoding: &str,
    sample: &str,
) -> String {
    let constants = shader_constants();
    let ReflectionCoordinates { common, setup, tap } = coordinates;
    let transport = concat!(
        wgsl!("atmosphere/storage.wgsl"),
        "\n",
        wgsl!("atmosphere/geometry.wgsl"),
        "\n",
    );
    let brdf = wgsl!("atmosphere/brdf.wgsl");
    let reflection = concat!(
        wgsl!(@bytes "atmosphere/reflection.wgsl"),
        wgsl!(@bytes "atmosphere/cube_direction.wgsl"),
        wgsl!(@bytes "atmosphere/reflection_lanes.wgsl"),
    );
    let taps = wgsl!(@bytes "atmosphere/reflection_taps.wgsl");
    let reduce = wgsl!(@bytes "atmosphere/reflection_reduce.wgsl");
    format!(
        "{constants}\n{transport}{common}\n{brdf}\n{encoding}\n// thrum-wgsl-source: atmosphere/reflection.wgsl\n{reflection}{setup}{taps}{tap}{sample}{reduce}\n// thrum-wgsl-end\n",
    )
}

pub(crate) fn dfg_source() -> String {
    format!(
        "const DFG_WORKGROUP_EDGE: u32 = {DFG_WORKGROUP_EDGE}u;
const PREFILTER_WORKGROUP: u32 = {PREFILTER_WORKGROUP}u;
{}
{}
{}
{}",
        shader_constants(),
        chain_constants(),
        wgsl!("atmosphere/brdf.wgsl"),
        wgsl!("atmosphere/dfg.wgsl")
    )
}

fn encoding_source(overlay: bool, first: u32, level: &str, sky: &str) -> String {
    if !overlay {
        return format!("{level} {{}}\n");
    }
    format!(
        "{}
@group(0) @binding({first}) var<storage, read_write> reflection_tags: ReflectionTags;
@group(0) @binding({}) var<storage, read_write> chain_encoding: vec4<u32>;
{level} {{ {sky} }}
",
        wgsl!("atmosphere/chart_lighting.wgsl"),
        first + 1,
    )
}

pub(crate) fn build_source(overlay: bool) -> String {
    format!(
        "{}{}{}",
        chain_constants(),
        encoding_source(
            overlay,
            2,
            "fn keep_sky_encoding()",
            "chain_encoding.x = reflection_tags.tags[0][0];",
        ),
        wgsl!("atmosphere/reflection_chain.wgsl")
    )
}

pub(crate) fn filter_source(overlay: bool) -> String {
    format!(
        "{}{}{}{}\n{}",
        shader_constants(),
        chain_constants(),
        encoding_source(
            overlay,
            4,
            "fn publish_chain_encoding(mip: u32)",
            "reflection_tags.tags[mip / 4u][mip % 4u] = chain_encoding.x;",
        ),
        wgsl!("atmosphere/cube_direction.wgsl"),
        wgsl!("atmosphere/reflection_filter.wgsl"),
    )
}
