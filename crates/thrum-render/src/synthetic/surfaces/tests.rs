use super::*;
use crate::synthetic::PreparedSynthetic;
use crate::{
    atmosphere::overlay::{ChartBindings, Lighting},
    capabilities::{AmbientOcclusionMethod, SunShadowMethod},
    hook::{SurfaceShader, is_taken},
    render_config::{MappedSunFilter, SunShadows},
    shaders::{AtmosphereVariant, CloudVariant, SceneVariant},
    synthetic::scene_source::fixtures::main_source,
};

fn module(source: &str) -> wgpu::naga::Module {
    let module = wgpu::naga::front::wgsl::parse_str(source)
        .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    wgpu::naga::valid::Validator::new(
        wgpu::naga::valid::ValidationFlags::all(),
        wgpu::naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .unwrap_or_else(|error| panic!("{}", error.emit_to_string(source)));
    module
}

#[test]
fn the_light_step_lights_what_was_kept_in_every_scene() {
    for (shadows, probes, reflections, laid) in [
        (SunShadows::Disabled, false, false, false),
        (SunShadows::Enabled, true, true, true),
    ] {
        let forward = main_source(SceneVariant {
            lighting: Lighting::Clear,
            atmosphere: AtmosphereVariant::Clear,
            cloud: CloudVariant::Absent,
            charts: ChartBindings::Uniform,
            wetness: None,
            sun_path: None,
            shadows,
            mapped_sun: MappedSunFilter::WideGather,
            sun: SunShadowMethod::Maps,
            lamps: None,
            soft_sun: false,
            occlusion: probes.then_some(AmbientOcclusionMethod::ScreenSpace),
            bounce: probes,
            probes,
            translucent: false,
            reflections,
            laid,
            view_sheet: false,
            rain: laid,
        });
        let module = module(&lit_source(&forward, shadows == SunShadows::Enabled));
        let entries = module.entry_points.iter();
        assert_eq!(
            entries
                .filter(|entry| entry.name.starts_with("shaded_"))
                .count(),
            2
        );
    }
}

/// A file may use any name that a refusal does not tell it to change.
#[test]
fn nothing_beside_a_game_s_file_has_a_name_that_is_not_kept_from_it() {
    let file = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
    let shader = SurfaceShader::new("assets/a.wgsl", file).unwrap();
    for (rule, camera) in [(false, false), (false, true), (true, false), (true, true)] {
        let module = module(&format!(
            "{}{}",
            shader.head(),
            SurfaceStage::library(rule, camera)
        ));
        let functions = module
            .functions
            .iter()
            .filter_map(|(_, it)| it.name.as_deref());
        let globals = module.global_variables.iter();
        let constants = module.constants.iter();
        let types = module.types.iter();
        let names = functions
            .chain(globals.filter_map(|(_, it)| it.name.as_deref()))
            .chain(constants.filter_map(|(_, it)| it.name.as_deref()))
            .chain(types.filter_map(|(_, it)| it.name.as_deref()));
        let free: Vec<_> = names
            .filter(|name| *name != "shade_surface" && !is_taken(name))
            .collect();
        assert!(free.is_empty(), "rule {rule} camera {camera}: {free:?}");
    }
}

/// Exercise the producer and consumer together on a curved receiver, with
/// every lamp and weather combination, independent of material and motion.
#[test]
fn kept_surface_bits_and_shadow_plane_survive_the_device() {
    let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
        "kept_surface_bits_and_shadow_plane_survive_the_device",
        None,
        crate::capabilities::DeviceProfile::Portable,
        &crate::synthetic::tests::support::NO_FEATURES,
    ) else {
        return;
    };
    let source = [
        wgsl!(@file "synthetic/surfaces/kept.wgsl"),
        r"
@group(0) @binding(0) var<storage, read_write> results: array<vec4<u32>>;
@compute @workgroup_size(64)
fn sample_kept(@builtin(global_invocation_id) index: vec3<u32>) {
    let i = index.x;
    let y = (f32(i) + 0.5) / 32768.0 - 1.0;
    let angle = f32((i * 40503u) & 65535u) * (6.283185307 / 65536.0);
    let r = sqrt(max(1.0 - y*y, 0.0));
    let n = vec3(cos(angle)*r, y, sin(angle)*r);
    let flags = ((i & 7u) << 4u) | ((i >> 2u) & 2u) | 9u;
    let packed = shaded_octahedral(n);
    let word = shaded_pack(packed, flags) | 0xfff00000u;
    let facing = shaded_direction(shaded_facing(word));
    let old = shaded_direction(round(packed * 511.0) / 511.0);
    results[i] = vec4(shaded_flags(word), bitcast<u32>(length(n-facing)),
        bitcast<u32>(length(n-old)), bitcast<u32>(facing.y));
}
",
    ]
    .concat();
    let bytes =
        crate::synthetic::tests::support::sample_grid(&device, &queue, source, "sample_kept", 1024);
    let mut square = [0.0f64; 2];
    let mut peak = [0.0f64; 2];
    let mut crossed = 0;
    for (i, sample) in bytes.as_chunks::<16>().0.iter().enumerate() {
        let [flags, new, old, y] = sample
            .as_chunks::<4>()
            .0
            .first_chunk::<4>()
            .unwrap()
            .map(u32::from_le_bytes);
        let id = u32::try_from(i).unwrap();
        assert_eq!(
            flags,
            (id << 4 & crate::abi::MaterialRecord::WEATHER)
                | ((id >> 2) & crate::abi::MaterialRecord::LAMP)
        );
        for (k, chord) in [new, old].into_iter().enumerate() {
            let degrees = 2.0 * (0.5 * f64::from(f32::from_bits(chord))).asin().to_degrees();
            square[k] += degrees * degrees;
            peak[k] = peak[k].max(degrees);
        }
        let was = (f64::from(id) + 0.5) / 32768.0 - 1.0;
        crossed += usize::from((was > 0.82) != (f32::from_bits(y) > 0.82));
    }
    let rms = square.map(|sum| (sum / 65536.0).sqrt());
    println!(
        "8/10 bits, 65536 normals, degrees RMS {rms:?}, peak {peak:?}, slope 0.82 crossings {crossed}"
    );
    assert!(rms[0] <= 0.45 && peak[0] < 1.0 && rms[1] < 0.12 && crossed < 128);
}

impl PreparedSynthetic {
    pub(crate) fn assert_shaded_arena(&self) {
        let stage = self.surfaces.as_ref().expect("material shaders").stage();
        let active = self.mesh_arena.buffers().expect("mesh buffers");
        let [vertices, indices] = stage.mesh();
        assert_eq!(vertices, active.vertices);
        assert_eq!(indices, active.indices);
    }
}
