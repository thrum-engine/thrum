//! Select the map and foam sources from immutable surface declarations.
use crate::{falls, foam::gpu::Foam, map_gpu::MapGpu};

#[derive(Clone, Copy)]
pub(super) struct Sheet {
    pub(super) pattern: bool,
    pub(super) plunging: bool,
    pub(super) cached: bool,
}

pub(super) fn map_source(map: Option<&MapGpu>, flow: bool, rain: bool) -> String {
    let Some(map) = map else {
        return include_str!("../open_surface.wgsl").to_owned();
    };
    let has_hollows = map.hollows_entry().is_some();
    let row = if flow {
        include_str!("../flow/surface_row.wgsl")
    } else {
        include_str!("../map_gpu/surface_row.wgsl")
    };
    let tail = if flow {
        ", body, limit_flow(raw_flow, depth, swash));\n"
    } else if map.has_rivers() {
        ", body);\n"
    } else {
        ");\n"
    };
    let mut source = map.sampling_source(3)
        + include_str!("../mapped_surface.wgsl")
        + row
        + "        owned, swash, loss, loss_without_long, row.water.yz, map_wave_track(point, body, row.water.yz)"
        + tail
        + include_str!("../mapped_surface_geometry.wgsl");
    if has_hollows {
        let motion = if rain {
            include_str!("../map_gpu/hollows_rain_motion.wgsl")
        } else {
            "    let rain = vec2f(0.0);\n"
        };
        source.push_str(include_str!("../map_gpu/hollows_surface.wgsl"));
        source.push_str(motion);
        source.push_str(include_str!("../map_gpu/hollows_motion.wgsl"));
        source.push_str(include_str!("../map_gpu/hollows_surface_pixel.wgsl"));
    }
    if let Some(kind) = map.isolated_flow().filter(|_| flow && !has_hollows) {
        source.push_str(&kind.pixel());
    } else {
        source.push_str(include_str!("../mapped_surface_pixel.wgsl"));
    }
    source
}

pub(super) fn foam_shader(
    foam: Option<&Foam>,
    falls: Option<&falls::Falls>,
    sheet: Sheet,
    flow: bool,
    spill: bool,
    isolated: bool,
) -> String {
    if let Some(foam) = foam {
        let lace = if flow {
            let receiver = falls.map_or_else(String::new, |falls| {
                format!("    let fall_receiver_mask = {}u;\n", falls.receiver_mask)
                    + include_str!("../falls/receiver_lace.wgsl")
            });
            // The one chart of an isolated river owns a flow layer.
            // Live flow and gauge switches only affect its sampled values.
            let lace = if isolated {
                include_str!("../foam/river_lace.wgsl")
            } else {
                concat!(
                    "    if map.flow_layers[row.body].x != 0u ",
                    include_str!("../foam/river_lace.wgsl"),
                    include_str!("../foam/other_lace.wgsl")
                )
            };
            format!("    var lace: f32;\n{receiver}{lace}\n")
        } else {
            include_str!("../foam/lace.wgsl").into()
        };
        foam.sample_source()
            + if sheet.pattern {
                include_str!("../foam/appearance_bindings.wgsl")
            } else {
                include_str!("../foam/procedural.wgsl")
            }
            + concat!(
                include_str!("../foam/noise.wgsl"),
                include_str!("../foam/wash.wgsl"),
                include_str!("../foam/wake_film.wgsl"),
                include_str!("../foam/swash.wgsl"),
                include_str!("../foam/appearance.wgsl")
            )
            + if sheet.cached {
                ""
            } else {
                include_str!("../foam/wake_cover.wgsl")
            }
            + include_str!("../foam/churn.wgsl")
            + &lace
            + if sheet.cached {
                include_str!("../foam/film.wgsl")
            } else {
                "    let front = 0.;\n"
            }
            + include_str!("../foam/cover.wgsl")
            + include_str!("../foam/agitation.wgsl")
            + if flow {
                include_str!("../foam/river_appearance.wgsl")
            } else {
                ""
            }
    } else {
        // The surf helpers are parsed even when the fragment skips foam.
        let agitate = if spill || flow {
            include_str!("../foam/agitation.wgsl")
        } else {
            "fn foam_agitation(_p:vec2<f32>, _current:vec2<f32>, _size:f32, _power:f32)->vec3<f32> {return vec3(0.);}"
        };
        include_str!("../foam/noise.wgsl").to_owned() + agitate + "const FOAM_ENABLED: bool = false;
         fn opposing_foam(_p:vec3<f32>, _level:f32)->vec3<f32> {return vec3(0.);}
         fn foam_surface(_p: vec3<f32>, _rest: vec2<f32>, _material:vec4<f32>, _r: SurfaceRow, _dx: vec2<f32>, _dy: vec2<f32>, _d: f32,
             _face: f32, _incline: f32, _folded: bool, _distant: f32, _grain:ptr<function,vec4<f32>>, _plume:ptr<function,vec2<f32>>) -> vec4<f32> { return vec4(0.0); }"
    }
}
