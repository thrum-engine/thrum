use super::*;
use crate::{
    atmosphere::overlay::{ChartBindings, Lighting},
    capabilities::{AmbientOcclusionMethod, SunShadowMethod},
    hook::{SurfaceShader, is_taken},
    shaders::{AtmosphereVariant, CloudVariant, SceneVariant},
    synthetic::scene_source::{MappedSunFilter, SunShadows, main_source},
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
