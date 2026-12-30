//! Assemble shader fragments for sky tracing, the overlay and the ground medium.
use super::{light, profile::DeckLight};
use crate::ground::lighting;
use std::fmt::Write as _;

const OVERLAY_SHADER: &str = concat!(
    include_str!("../layer.wgsl"),
    include_str!("billow.wgsl"),
    include_str!("trace_library.wgsl"),
    include_str!("shared_light.wgsl"),
    include_str!("ice.wgsl"),
    "fn cloud_placed(point: vec3<f32>, footprint: f32) -> vec4<f32> { return cloud_coarse_placed(point, footprint); }",
    include_str!("cube.wgsl"),
    include_str!("overlay.wgsl"),
);

#[expect(
    clippy::fn_params_excessive_bools,
    reason = "independent shader composition switches"
)]
pub(super) fn layer_shader(
    environment_shader: &str,
    transport: &str,
    reader: &str,
    shapes: bool,
    ground: bool,
    coarse: bool,
    use_textures: bool,
) -> String {
    let placed = placed_source(3, shapes, !coarse, coarse || ground);
    format!(
        "{environment_shader}\n{}\n{transport}\n{}\n{}\n{}\n{}\n{}\n{}\n{placed}\n{}",
        include_str!("params.wgsl"),
        light_source(2, use_textures, ground, reader),
        include_str!("light.wgsl"),
        light::SCATTERING,
        include_str!("transport.wgsl"),
        light::sun_source(2),
        include_str!("../erosion.wgsl"),
        lighting::trace_source(ground),
    )
}

// Generate the coarse sampler for the view volume and the Ground handover
// from the same code used by the overlay.
pub(crate) fn placed_source(group: u32, shapes: bool, detailed: bool, coarse: bool) -> String {
    let mut source = if shapes {
        format!(
            "{}\nfn cloud_placed_interval(point: vec3<f32>, ray: vec3<f32>) -> vec2<f32> {{
                return placed_ray_interval(point.xz - cloud.weather[0].xy, ray.xz);
            }}",
            crate::shapes::shader(group)
        )
    } else {
        "fn cloud_placed_interval(point: vec3<f32>, ray: vec3<f32>) -> vec2<f32> { return vec2(1e20); }".into()
    };
    let variants = [
        (
            detailed,
            "cloud_placed",
            "60.0 * cloud.physical.y",
            include_str!("placed.wgsl"),
        ),
        (
            coarse,
            "cloud_coarse_placed",
            "0.0",
            include_str!("placed_coarse.wgsl"),
        ),
    ];
    for (_, name, edge, erosion) in variants.into_iter().filter(|variant| variant.0) {
        writeln!(
            source,
            "\nfn {name}(point: vec3<f32>, footprint: f32) -> vec4<f32> {{"
        )
        .expect("shader function header");
        if shapes {
            writeln!(
                source,
                "    let medium = placed_sample(point - vec3(cloud.weather[0].x, 0.0, cloud.weather[0].y), footprint, {edge});"
            )
            .expect("placed-volume sample");
            source.push_str(include_str!("placed_column.wgsl"));
            source.push_str(erosion);
        } else {
            source.push_str("    return vec4(0.0);\n}\n");
        }
    }
    source
}

pub(super) fn overlay_source(
    environment: &thrum_render::atmosphere::EnvironmentProducts,
    shapes: bool,
    ground: bool,
    use_textures: bool,
    deck_light: DeckLight,
) -> String {
    let source = layer_shader(
        &environment.shader_source,
        OVERLAY_SHADER,
        crate::weather_volume::READ_SHADER,
        shapes,
        ground,
        true,
        use_textures,
    );
    format!("{source}\n{}", deck_light.constant())
}

pub(crate) fn density_and_light_source(group: u32, use_textures: bool, ground: bool) -> String {
    light_source(
        group,
        use_textures,
        ground,
        crate::weather_volume::READ_SHADER,
    )
}

fn light_source(group: u32, use_textures: bool, ground: bool, reader: &str) -> String {
    format!(
        "@group({group}) @binding(1) var columns: texture_2d_array<f32>;
         @group({group}) @binding(2) var optical: texture_2d_array<f32>;
         @group({group}) @binding(9) var<storage, read> cloud_phase: array<f32>;
         @group({group}) @binding(10) var<uniform> cloud_ambient: array<vec4<f32>, {}>;
         {}
         {}\n{}\n{}\n{}\n{}\n{}",
        if ground { 35 } else { 2 },
        crate::weather_volume::read_bindings(group, 20, 21, 22, use_textures),
        reader,
        crate::weather_volume::read_impl(use_textures),
        include_str!("../weather_volume/density.wgsl"),
        include_str!("../weather_volume/threshold.wgsl"),
        include_str!("column.wgsl"),
        include_str!("source_light.wgsl"),
    )
}
