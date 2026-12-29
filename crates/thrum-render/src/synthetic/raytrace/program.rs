//! The ray dispatch sizes, visibility passes and radiance evaluated at a hit.
//! The hardware and compute providers share the same lighting.
use crate::{capabilities::RayProvider, shaders::wgsl};

pub(super) const SOFT_TILE: u32 = 8;
pub(super) const AMBIENT_TILE: u32 = 8;

fn trace_source() -> &'static str {
    concat!(
        wgsl!("synthetic/raytrace/ambient_common.wgsl"),
        wgsl!("synthetic/raytrace/ambient_trace.wgsl"),
    )
}

pub(crate) fn ambient_visibility() -> String {
    format!(
        "enable wgpu_ray_query;\nconst AMBIENT_TILE: u32 = {AMBIENT_TILE}u;\n{}\n{}\n{}\n{}",
        wgsl!("synthetic/raytrace/shadows.wgsl"),
        wgsl!("synthetic/raytrace/visibility_receiver.wgsl"),
        trace_source(),
        wgsl!("synthetic/raytrace/ambient_visibility.wgsl"),
    )
}

pub(crate) fn combined_visibility() -> String {
    format!(
        "{}\n{}\n{}",
        soft_sun(),
        trace_source(),
        wgsl!("synthetic/raytrace/combined_visibility.wgsl")
    )
}

pub(crate) fn soft_sun() -> String {
    format!(
        "enable wgpu_ray_query;\nconst SOFT_SUN_TILE: u32 = {SOFT_TILE}u;\n{}\n{}\n{}\n{}\n{}",
        wgsl!("directional_light.wgsl"),
        wgsl!("synthetic/raytrace/shadows.wgsl"),
        wgsl!("synthetic/raytrace/soft_common.wgsl"),
        wgsl!("synthetic/raytrace/visibility_receiver.wgsl"),
        wgsl!("synthetic/raytrace/soft_visibility.wgsl"),
    )
}

pub(super) const OPEN_SKY: &str = "fn ray_hit_indirect_irradiance(_world_point: vec3<f32>, world_normal: vec3<f32>, _seen_from: vec3<f32>) -> vec3<f32> { return environment_diffuse(world_normal); }\n";

pub(crate) fn hit_radiance(group: u32, sun_optical_depth: bool) -> String {
    hit_with_indirect(RayProvider::Hardware, group, sun_optical_depth, OPEN_SKY)
}

/// Compose `hit_radiance.wgsl` with what answers its rays and a custom
/// `ray_hit_indirect_irradiance(world_point, world_normal, seen_from)` helper (e.g. reading the probe
/// volume).
pub(crate) fn hit_with_indirect(
    provider: RayProvider,
    group: u32,
    sun_optical_depth: bool,
    indirect_helper: &str,
) -> String {
    let cloud_helper = if sun_optical_depth {
        "fn ray_hit_cloud_factor(world_point: vec3<f32>) -> f32 { return cloud_factor(world_point); }\n"
    } else {
        "fn ray_hit_cloud_factor(_world_point: vec3<f32>) -> f32 { return 1.0; }\n"
    };
    let (rays, scene) = match provider {
        RayProvider::Hardware => (
            wgsl!("synthetic/raytrace/hardware.wgsl"),
            [
                "var ray_hit_structure: acceleration_structure",
                "var<storage, read> ray_hit_records: array<RayHitRecord>",
                "var<storage, read> ray_hit_normals: array<u32>",
            ],
        ),
        RayProvider::Compute => (
            wgsl!("synthetic/raytrace/compute/trace.wgsl"),
            [
                "var<storage, read> ray_nodes: array<RayNode>",
                "var<storage, read> ray_things: array<RayThing>",
                "var<storage, read> ray_triangles: array<array<vec4<f32>, 3>>",
            ],
        ),
    };
    let bindings: Vec<String> = scene
        .into_iter()
        .chain(["var<uniform> ray_hit_config: RayHitConfig"])
        .enumerate()
        .map(|(at, bound)| format!("@group({group}) @binding({at}) {bound};\n"))
        .collect();
    let bindings = bindings.concat();
    let lamp_body = wgsl!("synthetic/lamp_shadows/body.wgsl");
    let body = wgsl!("synthetic/raytrace/hit_radiance.wgsl");
    format!("{cloud_helper}{indirect_helper}{bindings}{lamp_body}{body}{rays}")
}
