use super::*;
use std::mem::offset_of;
/// What the scene lends, with nothing in it.
fn lent() -> String {
    [crate::abi::VIEW_BINDINGS_WGSL,crate::abi::ENVIRONMENT_LIGHT_WGSL,"
@group(1) @binding(18) var<uniform> environment_light: EnvironmentLight;
const SHADOW_RAIN_SIZE: u32 = 1024u;
struct DirectionalLight { direction_to_light: vec4<f32>, irradiance: vec4<f32> }
struct ShadowCascades {
    eye: vec4<f32>,
}
struct LateAir { transmission: vec3<f32>, scatter: vec3<f32> }
@group(1) @binding(0) var<uniform> light: DirectionalLight;
@group(1) @binding(1) var<uniform> shadows: ShadowCascades;
fn scene_storage_scale() -> f32 { return 1.0; }
fn sun_irradiance(at: vec3<f32>) -> vec3<f32> { return at; }
fn late_ambient(at: vec3<f32>, normal: vec3<f32>, open: f32) -> vec3<f32> { return normal * open; }
fn late_sunlight(at: vec3<f32>) -> vec3<f32> { return at; }
fn late_point_seen(at: vec3<f32>) -> f32 { return at.x; }
fn late_cloud(at: vec3<f32>) -> f32 { return at.y; }
fn late_air(at: vec3<f32>, pixel: vec4<f32>) -> LateAir { return LateAir(at, pixel.xyz); }
fn rain_random(cell: vec2<i32>, seed: u32) -> vec3<f32> { return vec3(f32(cell.x), f32(cell.y), f32(seed)); }
fn rain_noise(at: vec2<f32>) -> f32 { return at.x; }
fn rain_depth(texel: vec2<i32>) -> f32 { return f32(texel.x); }
"].join("\n")
}

#[test]
fn the_shader_reads_the_record_as_it_is_written() {
    use wgpu::naga;
    let module = naga::front::wgsl::parse_str(&gpu::source(&lent())).expect("WGSL");
    let mut checked = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    checked.validate(&module).expect("a valid shader");
    let read = |module: &naga::Module, name: &str| {
        let mut types = module.types.iter();
        let found = types.find(|(_, ty)| ty.name.as_deref() == Some(name));
        let Some(naga::TypeInner::Struct { members, span }) = found.map(|(_, ty)| &ty.inner) else {
            panic!("no struct {name}");
        };
        let offsets: Vec<_> = members.iter().map(|m| m.offset as usize).collect();
        (offsets, *span as usize)
    };
    let falling = [
        offset_of!(Falling, goes),
        offset_of!(Falling, snow_goes),
        offset_of!(Falling, boxes),
        offset_of!(Falling, snow_boxes),
        offset_of!(Falling, laps),
        offset_of!(Falling, snow_laps),
        offset_of!(Falling, air),
        offset_of!(Falling, medium),
        offset_of!(Falling, wind_meta),
        offset_of!(Falling, bolt),
        offset_of!(Falling, bolt_meta),
        offset_of!(Falling, lamps),
    ];
    assert_eq!(
        read(&module, "Falling"),
        (falling.to_vec(), size_of::<Falling>())
    );
    let lamp = [
        offset_of!(Lamp, at_reach),
        offset_of!(Lamp, light_outer),
        offset_of!(Lamp, toward_inner),
    ];
    assert_eq!(read(&module, "Lamp"), (lamp.to_vec(), size_of::<Lamp>()));
    // Fragment shading (including fullscreen `veil`) must never re-evaluate probe-backed
    // `sky_light`, `late_ambient`, or `sun_irradiance` per pixel.
    let veil_bolt = include_str!("veil_bolt.wgsl");
    let frag = veil_bolt
        .split_once("@fragment fn drop_fragment")
        .expect("drop_fragment entry")
        .1;
    assert!(
        !frag.contains("sky_light("),
        "sky_light must stay hoisted in drop_vertex, not called in drop_fragment"
    );
    let veil_fn = veil_bolt
        .split_once("fn veil(")
        .expect("veil helper")
        .1
        .split_once("@fragment fn drop_fragment")
        .expect("drop_fragment after veil")
        .0;
    assert!(
        !veil_fn.contains("late_ambient(") && !frag.contains("late_ambient("),
        "probe-backed late_ambient must stay hoisted in drop_vertex, not called per pixel in veil()"
    );
    assert!(
        !veil_fn.contains("late_sunlight("),
        "fog shafts must stay in half-res shafts.wgsl, never calling late_sunlight in veil()"
    );
    assert!(
        !veil_fn.contains("0.75487766"),
        "veil() must not use diagonal linear R2 dithering"
    );
    let fog_section = veil_fn
        .split_once("// A. Volumetric ground fog")
        .expect("fog section in veil")
        .1
        .split_once("// B. Wind-driven dust")
        .expect("dust section after fog")
        .0;
    assert_eq!(
        fog_section.matches("late_point_seen(").count(),
        0,
        "full-res veil() must do zero shadow-cascade fetches in the fog section"
    );
    assert!(
        fog_section.contains("sample_shaft_upsample("),
        "full-res veil() must bilaterally upsample the blurred half-res shaft buffer"
    );

    // Validate all half-res sun-shaft shaders (compute, fragment fallback, and LDS bilateral blur)
    // with `ValidationFlags::all()` and verify layout parity with Rust `Falling`/`Lamp`.
    let shafts_src = include_str!("shafts.wgsl");
    assert_eq!(
        shafts_src.matches("shaft_point_seen(").count(),
        1,
        "half-res 3-slice lagged tent filter must do exactly one shadow fetch per slice"
    );
    let compute_env = "
fn environment_sun_direction() -> vec3<f32> { return vec3(0.0, 1.0, 0.0); }
fn sun_irradiance(at: vec3<f32>) -> vec3<f32> { return at; }
fn cloud_factor(at: vec3<f32>) -> f32 { return at.x; }
fn environment_storage_scale() -> f32 { return 1.0; }
";
    let sun_vis = "fn point_sun_visibility(at: vec3<f32>) -> f32 { return at.x; }";
    for (label, wgsl) in [
        (
            "shafts compute (cloud)",
            gpu::shafts_compute_source(sun_vis, compute_env, true),
        ),
        (
            "shafts compute (clear)",
            gpu::shafts_compute_source(sun_vis, compute_env, false),
        ),
        (
            "shafts fragment fallback",
            gpu::shafts_render_source(&lent()),
        ),
        ("shafts bilateral blur", gpu::shafts_blur_source()),
    ] {
        let sub = naga::front::wgsl::parse_str(&wgsl).unwrap_or_else(|e| panic!("{label}: {e}"));
        for name in ["ViewRecord", "ViewAuxRecord"] {
            assert_eq!(read(&sub, name), read(&module, name), "{label}: {name}");
        }
        if label != "shafts bilateral blur" {
            for name in ["Falling", "Lamp"] {
                assert_eq!(read(&sub, name), read(&module, name), "{label}: {name}");
            }
        }
        let mut validator = naga::valid::Validator::new(
            naga::valid::ValidationFlags::all(),
            naga::valid::Capabilities::empty(),
        );
        validator
            .validate(&sub)
            .unwrap_or_else(|e| panic!("{label}: {e}"));
    }
}

#[test]
fn a_box_of_drops_takes_no_number_of_the_next() {
    for (at, most) in gpu::MOST.into_iter().enumerate() {
        let next = gpu::FIRST.get(at + 1).copied().unwrap_or(gpu::VEIL);
        assert!(gpu::FIRST[at] + most <= next, "rain box {at}");
    }
    for (at, most) in gpu::SNOW_MOST.into_iter().enumerate() {
        let next = gpu::SNOW_FIRST
            .get(at + 1)
            .copied()
            .unwrap_or(gpu::SAND_FIRST);
        assert!(gpu::SNOW_FIRST[at] + most <= next, "snow box {at}");
    }
    const {
        assert!(gpu::SAND_FIRST + gpu::SAND_MOST <= gpu::LEAVES_FIRST);
        assert!(gpu::LEAVES_FIRST + gpu::LEAVES_MOST <= gpu::BOLT_FIRST);
    }
    let said = include_str!("particles.wgsl");
    assert!(said.contains(&format!("BOX_DROPS: u32 = {}u", gpu::FIRST[1])));
    assert!(said.contains(&format!("SPLASHES: u32 = {}u", gpu::FIRST[3])));
    assert!(said.contains(&format!("VEIL: u32 = {}u", gpu::VEIL)));
    assert!(said.contains(&format!("SNOW_FIRST: u32 = {}u", gpu::SNOW_FIRST[0])));
    assert!(said.contains(&format!("SPINDRIFT: u32 = {}u", gpu::SNOW_FIRST[3])));
    assert!(said.contains(&format!("SAND_FIRST: u32 = {}u", gpu::SAND_FIRST)));
    assert!(said.contains(&format!("LEAVES_FIRST: u32 = {}u", gpu::LEAVES_FIRST)));
    assert!(said.contains(&format!("BOLT_FIRST: u32 = {}u", gpu::BOLT_FIRST)));
}

#[test]
fn the_snow_budget_stays_under_thirty_thousand() {
    assert_eq!(gpu::SNOW_MOST, [8_500, 10_000, 10_000, 1_500]);
    assert!(gpu::SNOW_MOST.into_iter().sum::<u32>() <= 30_000);
}
