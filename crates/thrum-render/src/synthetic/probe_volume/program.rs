//! Record declarations and read bindings for the probe passes and their consumers.
use super::math::{
    self, ATLAS_HEIGHT, ATLAS_WIDTH, DISTANCE_INTERIOR, IRRADIANCE_INTERIOR, RAYS_PER_PROBE,
    TOTAL_PROBES,
};
use crate::shaders::wgsl;
use std::fmt::Write;

/// The sizes of the volume for its shaders, with the records and the places that go by them.
fn records_wgsl() -> String {
    let [x, y, z] = math::GRID_DIMS;
    let mut source = format!(
        "const PROBE_GRID: vec3<u32> = vec3<u32>({x}u, {y}u, {z}u);\n\
         const PROBE_ATLAS_SIZE: vec2<u32> = vec2<u32>({ATLAS_WIDTH}u, {ATLAS_HEIGHT}u);\n\
         const PROBE_REACH: f32 = {:?};\n\
         const PROBE_NORMAL_BIAS: f32 = {:?};\n",
        math::REACH,
        math::NORMAL_BIAS,
    );
    for (name, size) in [
        ("PROBES_IN_CASCADE", math::PROBES_PER_CASCADE),
        ("PROBE_COUNT", TOTAL_PROBES),
        ("PROBES_HURRIED", math::HURRIED),
        ("PROBE_TURN", math::UPDATE_STRIDE),
        ("PROBE_RAYS", RAYS_PER_PROBE),
        ("PROBE_LIGHT_SIDE", IRRADIANCE_INTERIOR),
        ("PROBE_LIGHT_TILE", math::IRRADIANCE_TILE),
        ("PROBE_LIGHT_ROW", math::IRRADIANCE_ROW),
        ("PROBE_DISTANCE_SIDE", DISTANCE_INTERIOR),
        ("PROBE_DISTANCE_TILE", math::DISTANCE_TILE),
    ] {
        let _ = writeln!(source, "const {name}: u32 = {size}u;");
    }
    source + wgsl!("synthetic/probe_volume/records.wgsl")
}

/// The source of one of a step's shaders, which starts with the volume's records.
pub(crate) fn step_wgsl(parts: &[&str]) -> String {
    let mut source = records_wgsl();
    for part in parts {
        source.push('\n');
        source.push_str(part);
    }
    source
}

/// How the invocations that read the volume divide the eight probes round a place.
#[derive(Clone, Copy, Debug)]
pub(crate) enum Readers {
    /// Each reads all of them.
    Alone,
    /// The four pixels of a quad read two each. The shader holds `forward/quad.wgsl`.
    Quad,
}

/// WGSL that binds the probe volume in `group` and reads its light. The places are those of the
/// volume, its atlas and its sampler.
#[must_use]
pub(crate) fn read_wgsl(
    group: u32,
    [volume, atlas, sampler]: [u32; 3],
    readers: Readers,
) -> String {
    let readers = match readers {
        Readers::Alone => wgsl!("synthetic/probe_volume/alone.wgsl"),
        Readers::Quad => wgsl!("synthetic/probe_volume/in_quad.wgsl"),
    };
    format!(
        "{}\n\
         @group({group}) @binding({volume}) var<storage, read> probe_volume: ProbeVolume;\n\
         @group({group}) @binding({atlas}) var probe_atlas: texture_2d_array<f32>;\n\
         @group({group}) @binding({sampler}) var probe_sampler: sampler;\n{}\n{readers}\n{}",
        records_wgsl(),
        wgsl!("synthetic/probe_volume/atlas.wgsl"),
        wgsl!("synthetic/probe_volume/read.wgsl")
    )
}

/// WGSL helper supplied to `RAY-TRACING`'s batch provider so ray hits evaluate the
/// exact same `probe_irradiance(world_point, world_normal, seen_from, fallback)` as the forward
/// light step. Ray hits pass `vec3(0.0)` as the fallback, so that
/// a closed room never takes its first bounce from the open sky.
#[must_use]
pub(crate) fn hit_indirect_wgsl(group: u32) -> String {
    format!(
        "{}\n\
         fn ray_hit_indirect_irradiance(world_point: vec3<f32>, world_normal: vec3<f32>, seen_from: vec3<f32>) -> vec3<f32> {{\n\
             return probe_irradiance(world_point, world_normal, seen_from, vec3<f32>(0.0));\n\
         }}\n",
        read_wgsl(group, [0, 1, 2], Readers::Alone),
    )
}

/// Where the forward light group binds the volume, its atlas and its sampler.
pub(in crate::synthetic) const FORWARD_SLOTS: [u32; 3] = [
    crate::light_group::PROBE_VOLUME,
    crate::light_group::PROBE_ATLAS,
    crate::light_group::PROBE_SAMPLER,
];
