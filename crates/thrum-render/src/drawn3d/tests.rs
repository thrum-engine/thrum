use super::*;
use glam::Vec3;
use std::mem::offset_of;

/// What the scene lends, with nothing in it.
const LENT: &str = "
struct ViewRecord { view_proj: mat4x4<f32>, unjittered_view_proj: mat4x4<f32>, previous_view_proj: mat4x4<f32>, camera_xyz_time: vec4<f32> }
struct ViewAuxRecord { inverse_view_proj: mat4x4<f32>, viewport_inv_viewport: vec4<f32> }
struct DirectionalLight { direction_to_light: vec4<f32> }
struct LateAir { transmission: vec3<f32>, scatter: vec3<f32> }
@group(0) @binding(0) var<uniform> view: ViewRecord;
@group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;
@group(1) @binding(0) var<uniform> light: DirectionalLight;
@group(1) @binding(12) var<uniform> scene_exposure: vec4<f32>;
fn scene_storage_scale() -> f32 { return scene_exposure.x; }
fn late_surface(base: vec3<f32>, roughness: f32, pixel: vec4<f32>, at: vec3<f32>, normal: vec3<f32>,
    dx: vec3<f32>, dy: vec3<f32>) -> vec3<f32> { return base * roughness + pixel.xyz + at + normal + dx + dy; }
fn late_ambient(at: vec3<f32>, normal: vec3<f32>, open: f32) -> vec3<f32> { return normal * open; }
fn late_sunlight(at: vec3<f32>) -> vec3<f32> { return at; }
fn late_air(at: vec3<f32>, pixel: vec4<f32>) -> LateAir { return LateAir(at, pixel.xyz); }
";

#[test]
fn the_shaders_read_the_records_as_they_are_written() {
    use wgpu::naga;
    let module = naga::front::wgsl::parse_str(&gpu::source(LENT)).expect("WGSL");
    let mut checked = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::SHADER_FLOAT16_IN_FLOAT32,
    );
    checked.validate(&module).expect("a valid shader");
    let members = |name: &str| {
        let mut types = module.types.iter();
        let found = types.find(|(_, ty)| ty.name.as_deref() == Some(name));
        let naga::TypeInner::Struct { members, span } = &found.expect("a record").1.inner else {
            panic!("{name} is no struct");
        };
        let offsets: Vec<_> = members
            .iter()
            .map(|member| member.offset as usize)
            .collect();
        (offsets, *span as usize)
    };
    macro_rules! layout {
        ($record:ty, $($field:ident),+) => {
            (vec![$(offset_of!($record, $field)),+], size_of::<$record>())
        };
    }
    assert_eq!(
        members("Quad"),
        layout!(Quad, a, wide_a, b, wide_b, colour, light, look, seed, extra)
    );
    assert_eq!(size_of::<Quad>(), 64);
    assert_eq!(
        members("Mark"),
        layout!(
            Mark,
            at,
            alpha,
            right,
            half_width,
            up,
            half_height,
            normal,
            look,
            frame
        )
    );
    assert_eq!(size_of::<Mark>(), 80);
}

#[test]
fn the_strip_of_a_box_shows_its_twelve_triangles_outwards() {
    let corner = |vertex: u32| {
        let part = |bits: u32| f32::from(u8::from(bits & (1 << vertex) != 0)) * 2.0 - 1.0;
        Vec3::new(part(0x287a), part(0x02af), part(0x31e3))
    };
    let mut area = 0.0;
    for first in 0..12 {
        let [a, b, c] = [first, first + 1, first + 2].map(corner);
        let out = (b - a).cross(c - a) * if first % 2 == 0 { 1.0 } else { -1.0 };
        assert!(out.dot(a + b + c) > 0.0, "triangle {first} faces in");
        area += out.length() / 2.0;
    }
    assert!((area - 24.0).abs() < 1e-4, "{area}");
}

#[test]
fn a_batch_takes_what_reads_the_same_sheet_and_what_reads_none() {
    let mut batches = Vec::new();
    for (index, sheet) in [None, Some(1), None, Some(1), Some(0), None]
        .into_iter()
        .enumerate()
    {
        join(&mut batches, sheet, index);
    }
    let sheets: Vec<_> = batches
        .iter()
        .map(|b| (b.sheet, b.records.clone()))
        .collect();
    assert_eq!(sheets, [(Some(1), 0..4), (Some(0), 4..6)]);
}
