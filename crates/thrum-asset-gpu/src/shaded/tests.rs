use super::programs::{FRAME, source};
use thrum_render::hook::SurfaceShader;
use thrum_render::hook::is_taken;

const PLAIN: &str = "fn shade_surface(sample: SurfaceSample) -> Surface { return sample.surface; }";
const FULL: &str = "struct Inputs { gone: f32, tint: vec3<f32> }
const REACH = 0.25;
fn move_surface(sample: PointSample) -> vec3<f32> {
    return sample.normal * thrum_noise(sample.place * 4.0 + thrum.time) * REACH * inputs.gone;
}
fn shade_surface(sample: SurfaceSample) -> Surface {
    var surface = sample.surface;
    surface.there = thrum_noise(sample.place * 6.0) > inputs.gone;
    surface.glow = inputs.tint * thrum.scene_time;
    return surface;
}";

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

/// A file may use any name that a refusal does not tell it to change, on every form and in every pass.
#[test]
fn a_file_is_sound_on_every_form_and_meets_no_name_of_the_engines() {
    for file in [PLAIN, FULL] {
        let shader = SurfaceShader::new("assets/a.wgsl", file).unwrap();
        for (model, camera) in [(false, true), (false, false), (true, true), (true, false)] {
            let module = module(&source(&shader, model, camera));
            assert!(
                module.global_variables.iter().all(|(_, var)| var
                    .binding
                    .as_ref()
                    .is_none_or(|binding| binding.group != 1)),
                "a surface maker must never bind forward lighting"
            );
            let frame = module.types.iter().find_map(|(_, ty)| {
                if ty.name.as_deref() != Some("ShadedFrame") {
                    return None;
                }
                match ty.inner {
                    wgpu::naga::TypeInner::Struct { span, .. } => Some(u64::from(span)),
                    _ => None,
                }
            });
            assert_eq!(frame, Some(FRAME));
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
            let own = ["shade_surface", "move_surface", "Inputs", "REACH"];
            let met: Vec<_> = names
                .filter(|name| !own.contains(name) && !is_taken(name))
                .collect();
            assert!(met.is_empty(), "model {model} camera {camera}: {met:?}");
        }
    }
}
