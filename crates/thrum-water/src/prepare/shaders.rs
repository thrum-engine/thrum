//! Water surface shader composition and mesh generation.

use super::{
    grid::{
        PLUNGE_RING_HALF_WIDTH, SEA_RING_HALF_WIDTH, SURF_EIGHT_METRE_RING_HALF_WIDTH,
        SURF_FINE_RING_HALF_WIDTH, SURF_FOUR_METRE_RING_HALF_WIDTH,
        SURF_HALF_METRE_RING_HALF_WIDTH, SURF_METRE_RING_HALF_WIDTH,
        SURF_TWO_METRE_RING_HALF_WIDTH, TIDAL_RING_HALF_WIDTHS,
    },
    hollow_tiles,
    mesh::{self, Geometry, OffshoreRing, WaterDraw},
    river_helpers, surface,
};
use crate::{
    RAIN_GAIN_WGSL, VIEW_RECORDS, falls,
    foam::gpu::Foam,
    interaction::gpu::Interaction,
    map_gpu::{self, MapGpu},
    optics,
    surf::SurfGpu,
    underwater, wet_ground,
};
use thrum_render::contribution::SceneSurface;

pub(super) const WET_GROUND_BINDING: u32 = 26;
pub(super) const SURFACE_FRAME: &str = include_str!("../surface_frame.wgsl");

pub(super) const RIVER_LENS_CELLS: i32 = 10;
pub(super) const UNUSED_UNDERSIDE: &str = "
    pub(super) const RIVER_LENS = false;
    pub(super) fn river_submerged(_pixel: vec2<i32>) -> bool {return false;}
    pub(super) fn water_underside(input: VertexOut, n: vec3<f32>, v: vec3<f32>, variance: f32, foam: f32,
    sky: vec3<f32>, surface_sun: vec3<f32>) -> vec4<f32> { return vec4(0.0); }
    pub(super) fn previous_lens_clip(world: vec3<f32>) -> vec3<f32> { return vec3(0.0); }
    pub(super) fn switched_lens_medium(pixel: vec2<u32>, before: vec3<f32>) -> bool { return false; }
";

#[derive(Clone, Copy)]
pub(super) enum SurfaceWaves {
    Still,
    Wind,
    RainAndWind,
}

impl SurfaceWaves {
    pub(super) fn shader_settings(self, flow: bool) -> String {
        let Self::RainAndWind = self else {
            return "\npub(super) const WIND_BASE_MIP = 0;\n".into();
        };
        format!(
            "\npub(super) const WIND_BASE_MIP = {};\npub(super) const RAIN_FIRST_LAYER = {}u;\npub(super) const RAIN_SHARED_LAYERS = {}u;\n{}{}",
            thrum_sea::rain::WIND_BASE_MIP,
            thrum_sea::rain::FIRST_LAYER,
            thrum_sea::rain::SHARED_LAYERS + if flow { 10 } else { 0 },
            RAIN_GAIN_WGSL,
            include_str!("../rain.wgsl"),
        )
    }
}

#[expect(
    clippy::too_many_lines,
    reason = "draw variants share shader assembly and layout"
)]

#[derive(Clone, Copy)]
pub(super) enum ShaderOptics {
    Disabled,
    Surface,
    Film,
}

pub(super) fn overlay_source(
    waves: SurfaceWaves,
    foam: bool,
    rivers: bool,
    shore: bool,
    visibility: &str,
) -> String {
    let variance = if matches!(waves, SurfaceWaves::Still) {
        "fn overlay_variance(_input: VertexOut) -> f32 { return 0.0; }".into()
    } else {
        let motion = if rivers {
            "    let motion = river_surface_motion(input.rest, row);\n"
        } else {
            "    let motion = cascade_motion(input.rest, row.current, row.track, water.carriage.w, water.carriage.y);\n"
        };
        format!(
            "fn overlay_variance(input: VertexOut) -> f32 {{\n
            // The overlay shades the original raster triangle, like the ordinary sheet.
            let project_footprint = true;
            {}
            let row = surface_pixel(input.rest, input.body);
            {motion}{}
            return max(0.0, covariance.x + covariance.z);\n}}",
            include_str!("../surface_fragment_derivatives.wgsl"),
            include_str!("../surface_shading.wgsl")
        )
    };
    let stocks = if foam {
        "fn overlay_stocks(point: vec2<f32>, current: vec2<f32>) -> vec4<f32> {
            let drift = current + 0.027 * foam_settings.time_wind.zw;
            return foam_at(point, drift);
        }"
    } else {
        "fn overlay_stocks(_point: vec2<f32>, _current: vec2<f32>) -> vec4<f32> { return vec4(0.0); }"
    };
    let shore = if shore {
        SurfGpu::transform_source(1, 0) + include_str!("../overlay_shore.wgsl")
    } else {
        "fn overlay_shore(_input: VertexOut) -> vec4<f32> { return vec4(0.0); }".into()
    };
    format!(
        "{variance}\n{stocks}\n{shore}\n{visibility}\n{}",
        include_str!("../overlay.wgsl")
    )
}

/// What rings and freezes the surface under weather, and the light steps that read it. Where the
/// scene has no weather or no shadow uniform, the source has no word of it.
pub(super) fn rain_rings(surface: &SceneSurface<'_>, shadowed: bool) -> [&'static str; 4] {
    if surface.rain && shadowed && surface.shadow.is_some() {
        [
            surface.rain_rings_shader(shadowed),
            include_str!("../surface/ice_warp.wgsl"),
            include_str!("../surface/rain_rings.wgsl"),
            include_str!("../surface/weather_ice.wgsl"),
        ]
    } else {
        [""; 4]
    }
}

/// The Sun's light at the surface, through the clouds of a scene that has them.
pub(super) const fn water_sun(surface: &SceneSurface<'_>) -> &'static str {
    if surface.sun_optical_depth {
        "fn water_sun(point: vec3<f32>) -> vec3<f32> { return sun_irradiance(point) * cloud_factor(point); }"
    } else {
        "fn water_sun(point: vec3<f32>) -> vec3<f32> { return sun_irradiance(point); }"
    }
}

pub(super) fn shader_source(
    surface: &SceneSurface<'_>,
    library: &str,
    map: Option<&MapGpu>,
    wake: bool,
    foam: Option<&Foam>,
    optics: ShaderOptics,
    (waves, track_history, depth_first, sheet): (SurfaceWaves, bool, bool, surface::Sheet),
    flow: bool,
    falls: Option<&falls::Falls>,
) -> String {
    let plunging = sheet.plunging;
    let gather = matches!(optics, ShaderOptics::Surface);
    let rain = matches!(waves, SurfaceWaves::RainAndWind);
    let waves = !matches!(waves, SurfaceWaves::Still);
    let sun = water_sun(surface);
    let has_hollows = map.is_some_and(|map| map.hollows_entry().is_some());
    let has_rivers = map.is_some_and(MapGpu::has_rivers);
    let spill = map.is_some_and(MapGpu::has_spillway);
    let isolated = map.and_then(MapGpu::isolated_flow).is_some();
    let shadowed = has_hollows || has_rivers || surface.sun_path.is_some() || surface.rain;
    let sun_visibility = surface.point_sun_visibility_shader(shadowed);
    let wind_speed = river_helpers::weather_wind_speed(surface);
    let [ring, ice_warp, ringed, iced] = rain_rings(surface, shadowed);
    // The opt-out composition reproduces the existing surface source byte for byte.
    let (rain_geometry, rain_normal) = if rain {
        (
            include_str!("../rain_geometry_sum.wgsl"),
            include_str!("../rain_normal_sum.wgsl"),
        )
    } else {
        ("", "")
    };
    let vertex_route = if has_hollows {
        "    if vertex.z < 0.0 { return hollows_vertex(vertex, body, track_history); }\n"
    } else {
        ""
    };
    let (varying, vertex_output, fragment_entry, fragment_row) = if has_rivers {
        (
            "    @location(1) rest:vec2<f32>, @location(2) river:vec2<f32>,\n",
            "vec2(row.level,vertex.z)",
            include_str!("../map_gpu/river_fragment_entry.wgsl"),
            "    var row=source;\n    let river_edge=clamp(fwidth(input.world.y - row.bed), 0.014, 0.045);\n",
        )
    } else {
        (
            "    @location(1) rest:vec2<f32>, @location(2) velocity:vec3<f32>,\n",
            "f.velocity.xyz",
            "@fragment fn water_fragment(input:VertexOut, @builtin(front_facing) faces_camera:bool)->Output {\n    let project_footprint = true;\n",
            "    var row=surface_pixel(input.rest,input.body);\n",
        )
    };
    let fall_optics = falls.is_some() && matches!(optics, ShaderOptics::Surface);
    let paths: &str = match optics {
        ShaderOptics::Disabled => &optics::DEEP_COLUMN,
        ShaderOptics::Surface | ShaderOptics::Film => OPTICAL_PATHS,
    };
    let reflectors = match optics {
        ShaderOptics::Disabled => "",
        ShaderOptics::Surface if fall_optics => include_str!("../falls/reflect.wgsl"),
        ShaderOptics::Surface | ShaderOptics::Film => include_str!("../optics/scenery.wgsl"),
    };
    format!(
        "{}\n{sun}\n{sun_visibility}\n{wind_speed}\nconst FALL_OPTICS = {fall_optics};\n{reflectors}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}\n{}",
        library,
        VIEW_RECORDS,
        include_str!("../fresnel.wgsl").to_owned() + ring + ice_warp,
        if rain {
            if flow {
                concat!(
                    include_str!("../sampling_weights.wgsl"),
                    include_str!("../flow/sampling_wind.wgsl"),
                    include_str!("../sampling_shared.wgsl")
                )
            } else {
                concat!(
                    include_str!("../sampling_weights.wgsl"),
                    include_str!("../sampling_wind.wgsl"),
                    include_str!("../sampling_shared.wgsl")
                )
            }
        } else {
            concat!(
                include_str!("../sampling_weights.wgsl"),
                include_str!("../sampling.wgsl")
            )
        },
        crate::records::SURFACE_FIELD.to_owned() + include_str!("../surface/footprint.wgsl"),
        Interaction::surface_source(wake, track_history, has_rivers),
        crate::flow::carriage_source(flow).into_owned()
            + include_str!("../surface/field_math.wgsl")
            + &if waves {
                let motion = if has_rivers {
                    "    let motion = river_surface_motion(point, row);\n"
                } else {
                    "    let motion = cascade_motion(point, row.current, row.track, water.carriage.w, water.carriage.y);\n"
                };
                include_str!("../surface.wgsl").to_owned() + motion
                    + include_str!("../surface_cascades.wgsl")
                    + rain_geometry
                    + if flow { include_str!("../flow/geometry.wgsl") } else { "" }
                    + "    return SurfaceField(f, contact, shift);\n}\n"
            } else {
                include_str!("../surface/still.wgsl").into()
            }
            + if waves && track_history {
                include_str!("../wave_history.wgsl")
            } else {
                "fn accepted_displacement(_point: vec2<f32>, _spacing: f32, _row: SurfaceRow, _short_only: bool) -> vec4<f32> { return vec4(0.0); }"
            }
            + include_str!("../surface_vertex.wgsl")
            + if has_rivers { "    body: u32,\n" } else { "" }
            + if flow { "    flow_gains: vec2<f32>,\n" } else { "" }
            + "}\n"
            + include_str!("../crest_map.wgsl")
            + include_str!("../crest.wgsl")
            + SURFACE_FRAME
            + "struct VertexOut {\n    "
            // Mixed maps and sea depth draw the same geometry through
            // distinct pipelines. Keep raster positions invariant on Metal.
            + if has_rivers || depth_first { "@invariant " } else { "" }
            + include_str!("../surface_vertex_output.wgsl")
            + varying
            + include_str!("../surface_vertex_entry.wgsl")
            + vertex_route
            + if has_rivers { include_str!("../map_gpu/river_lens_rest.wgsl") } else { "" }
            + include_str!("../surface_vertex_geometry.wgsl")
            + if has_rivers { include_str!("../map_gpu/river_lens_vertex.wgsl") } else { "" }
            + "    return VertexOut(clip,world,rest,"
            + vertex_output
            + include_str!("../surface_vertex_return.wgsl")
            + include_str!("../surface/glitter.wgsl")
            + include_str!("../foam/reflectance.wgsl")
            + include_str!("../underwater/bubbles.wgsl")
            + crate::surf::SECTION_OPTICS
            + if waves { include_str!("../surface/exit_wind.wgsl") } else {
                "fn exit_wind(_h:Hollow,w:Wall,_ray:vec3<f32>,_world:vec3<f32>,_g:vec3<f32>,_p:f32,_f:f32,_tail:f32,a:f32)->vec4<f32>{return vec4(w.normal,a);}\n"
            }
            + include_str!("../surface_fragment.wgsl")
            + fragment_entry
            + include_str!("../surface_fragment_derivatives.wgsl")
            + fragment_row
            + if has_hollows && gather {
                include_str!("../map_gpu/hollows_contact.wgsl")
            } else {
                "    let hollow_surface = false;\n"
            }
            + if has_rivers {
                "    let motion = river_surface_motion(input.rest, row);\n"
            } else {
                "    let motion = cascade_motion(input.rest, row.current, row.track, water.carriage.w, water.carriage.y);\n"
            }
            + if waves { include_str!("../surface_shading.wgsl") }
                else { include_str!("../surface/still_shading.wgsl") }
            + rain_normal
            + if flow {
                concat!(include_str!("../flow/normal.wgsl"), include_str!("../flow/shallow.wgsl"))
            } else { "" }
            + ringed
            + if spill { include_str!("../surface/spillway.wgsl") } else { "" }
            + include_str!("../surface_lighting.wgsl")
            + if plunging {
                include_str!("../surface/sheet_lighting.wgsl")
            } else {
                include_str!("../surface/level_lighting.wgsl")
            }
            + include_str!("../surface/interface.wgsl")
            + if flow { include_str!("../foam/river_contact.wgsl") } else { "" }
            + include_str!("../surface/radiance.wgsl")
            + if plunging { include_str!("../surface/jet.wgsl") } else { "" }
            + include_str!("../surface/highlights.wgsl")
            + iced
            + if falls.is_some() && gather { include_str!("../falls/pool_light.wgsl") } else { "" }
            + if has_hollows && gather {
                include_str!("../map_gpu/hollows_transport.wgsl")
            } else {
                ""
            }
            + if isolated {
                // A chart is drawn in slot one. Only the sea has a horizon skirt in slot zero.
                "    let air = environment_aerial(input.world, uv);\n"
            } else {
                include_str!("../surface/horizon.wgsl")
            }
            + include_str!("../surface_atmosphere.wgsl")
            + match optics {
                ShaderOptics::Disabled => "    var opacity = surface_opacity(row,input.world,v.y);\n",
                ShaderOptics::Surface | ShaderOptics::Film =>
                    "    var opacity = smoothstep(0.0,OPAQUE_WATER_DEPTH,paths.edge_depth);\n",
            }
            + if spill && gather {
                include_str!("../surface/spill_contact.wgsl")
            } else { "" }
            + if has_rivers && gather {
                "    let river_edge_weight = river_bed_weight(input.world.xz, row);\n    if river_edge_weight > 0.0 { opacity = mix(opacity, smoothstep(0.0, river_edge, paths.edge_depth), river_edge_weight); }\n"
            } else { "" }
            + if has_hollows && gather {
                include_str!("../map_gpu/hollows_composite.wgsl")
            } else {
                ""
            }
            + include_str!("../surface_composite.wgsl"),
        paths,
        surface::map_source(map, flow, rain),
        surface::foam_shader(foam, falls, sheet, flow, spill, isolated),
    )
}

#[cfg(not(target_arch = "wasm32"))]
pub(super) fn sampled_textures(source: &str, entry: &str) -> usize {
    use wgpu::naga;
    let module = naga::front::wgsl::parse_str(source).expect("water WGSL");
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(&module)
    .expect("validate water surface");
    let index = module
        .entry_points
        .iter()
        .position(|point| point.name == entry)
        .expect("water surface entry");
    module
        .global_variables
        .iter()
        .filter(|(handle, global)| {
            matches!(
                module.types[global.ty].inner,
                naga::TypeInner::Image {
                    class: naga::ImageClass::Sampled { .. } | naga::ImageClass::Depth { .. },
                    ..
                }
            ) && !info.get_entry_point(index)[*handle].is_empty()
        })
        .count()
}

// Shared by the ordinary and falling-film reflectors selected above.
pub(super) const OPTICAL_PATHS: &str = concat!(
    include_str!("../optics/column.wgsl"),
    include_str!("../optics/regions.wgsl"),
    include_str!("../optics/paths.wgsl"),
    "\n",
    include_str!("../optics/trace.wgsl"),
    "\n",
    include_str!("../optics/reflection.wgsl"),
    "\n",
    include_str!("../optics/surface_paths.wgsl"),
    include_str!("../optics/basin.wgsl"),
    include_str!("../optics/transmission.wgsl"),
    "\n",
);

/// A film is drawn either over the beach, over hollows, or over both.
/// Only a mapped shore binds the field and the level's wet support.
pub(super) const BEACH_FILM: &str = concat!(
    include_str!("../foam/film_entry.wgsl"),
    include_str!("../foam/shore_light.wgsl"),
    "fn film_light(pixel:vec4f, depth:f32, ground:vec3f, bed_normal:vec3f) -> Output { return shore_light(ground,bed_normal,pixel.xy*view_aux.viewport_inv_viewport.zw); }\n",
);

pub(super) fn compose_shore_support(source: &str, wet: &thrum_render::wetness::PreparedWetness) -> String {
    source.to_owned()
        + BEACH_FILM
        + include_str!("../foam/damp_shore.wgsl")
        + &wet_ground::film_field(wet, WET_GROUND_BINDING, false)
}

pub(super) fn compose_rain_film(
    mut source: String,
    wet: &thrum_render::wetness::PreparedWetness,
    shore: bool,
    rain: bool,
) -> String {
    use std::fmt::Write;
    source.push_str(include_str!("../foam/film_entry.wgsl"));
    if shore {
        source.push_str(include_str!("../foam/shore_light.wgsl"));
        source.push_str(include_str!("../foam/damp_shore.wgsl"));
    } else {
        source.push_str("fn shore_light(ground:vec3f, normal:vec3f, uv:vec2f) -> Output { discard; return Output(vec4(0.0), vec2(0.0), 0.0); }\n");
    }
    source.push_str(include_str!("../foam/standing.wgsl"));
    source.push_str(&wet_ground::film_field(
        wet,
        WET_GROUND_BINDING,
        rain,
    ));
    writeln!(
        source,
        "const FILM_REFLECTION_REACH: f32 = {};",
        optics::FILM_REFLECTION_REACH
    )
    .expect("film reflection reach");
    source.push_str(include_str!("../wet_film.wgsl"));
    source.push_str(if rain {
        include_str!("../wet_film_rings.wgsl")
    } else {
        "fn film_rings(_ground: vec3<f32>, _n: vec3<f32>, _footprint: f32) -> vec2<f32> { return vec2(0.0); }"
    });
    source
}

pub(super) fn has_tidal_join(map: &thrum_water_model::Map) -> bool {
    use thrum_water_model::BodyKind;
    (0..map_gpu::BODY_LIMIT)
        .map_while(|body| map.body(body))
        .any(|body| {
            matches!(&body.kind, BodyKind::Chart(chart)
            if chart.ends.iter().any(|end| end.mouth && map.body(end.body).is_some_and(|joined|
                matches!(joined.kind, BodyKind::Sea))))
        })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "GPU vertices and at most 16 body slots"
)]
pub(super) fn surface_mesh(
    map: Option<&thrum_water_model::Map>,
    tidal_grid: bool,
    surf: bool,
    retain_rest_mesh: bool,
    ripple_focus: Option<[f64; 2]>,
    chart_reach: Option<f32>,
) -> Geometry {
    let mut geometry = Geometry {
        rest_mesh: retain_rest_mesh.then(underwater::RestMesh::default),
        ..Geometry::default()
    };
    let Some(map) = map else {
        for level in 0..17 {
            geometry.sea_ring(
                level,
                SEA_RING_HALF_WIDTH,
                if level == 0 {
                    0
                } else {
                    SEA_RING_HALF_WIDTH / 2
                },
                false,
                false,
                None,
            );
        }
        geometry.join_indices();
        return geometry;
    };
    for (body, receiver) in map_gpu::river_receivers(map).into_iter().enumerate() {
        let Some(declaration) = map.body(body) else {
            break;
        };
        let first = geometry.vertices.len() as u32;
        if matches!(declaration.kind, thrum_water_model::BodyKind::Sea) {
            let (origin, step, extent) = map.bed().lattice();
            let upper: [f64; 2] =
                std::array::from_fn(|a| origin[a] + (extent[a] - 1) as f64 * step);
            let bed = [origin, upper].map(|p| p.map(|v| v as f32));
            let levels = [declaration.stage.min, declaration.stage.max]
                .map(|offset| (declaration.level + offset) as f32);
            let mut previous_half_width = 0;
            // Inside an open tube the lip crosses the sky within metres
            // of the eye. Resolve the same sheet for all passes and the
            // oriented lens cut, with two small rings inside the 25 cm grid.
            let first_level = if surf
                && let Some(run) = map.surf_profile().and_then(|p| p.section.breaker())
                && run.runup().is_none()
                && run.strike().is_some()
            {
                geometry.plunge_centre = mesh::plunge_centre(run.reach(), run.transect().1);
                -2
            } else {
                i32::from(tidal_grid)
            };
            for level in first_level..17 {
                let half_width = match (surf, level) {
                    (true, ..0) => PLUNGE_RING_HALF_WIDTH,
                    (true, 0) => SURF_FINE_RING_HALF_WIDTH,
                    (true, 1) => SURF_HALF_METRE_RING_HALF_WIDTH,
                    (true, 2) => SURF_METRE_RING_HALF_WIDTH,
                    (true, 3) => SURF_TWO_METRE_RING_HALF_WIDTH,
                    (true, 4) => SURF_FOUR_METRE_RING_HALF_WIDTH,
                    // Keep the mesh transition apart from the coarse foam window's edge.
                    (true, 5) => SURF_EIGHT_METRE_RING_HALF_WIDTH,
                    _ if tidal_grid => TIDAL_RING_HALF_WIDTHS
                        .get(usize::try_from(level - first_level).expect("tidal ring"))
                        .copied()
                        .unwrap_or(SEA_RING_HALF_WIDTH),
                    _ => SEA_RING_HALF_WIDTH,
                };
                let spacing = 0.25 * 2.0_f32.powi(level);
                // Include the shifted patch when proving the ring is fully off the bed.
                let extra = if level < 0 {
                    let [x, z] = geometry.plunge_centre;
                    x.abs().max(z.abs()) as f32 * 0.25
                } else {
                    0.0
                };
                let radius = half_width as f32 * spacing + extra;
                geometry.sea_ring(
                    level,
                    half_width,
                    previous_half_width / 2,
                    surf,
                    receiver && level <= 3,
                    (radius < 524_288.0).then_some(OffshoreRing {
                        radius,
                        levels,
                        bed,
                    }),
                );
                previous_half_width = half_width;
            }
        } else if let thrum_water_model::BodyKind::Hollows(hollows) = &declaration.kind {
            geometry
                .hollow_tiles
                .push(hollow_tiles::Rectangle::new(first, hollows));
            geometry.hollows(hollows, (body + 1) as f32);
        } else if let Some([min, max]) = map.surface_bounds(body) {
            // Tile fine enough for geometry in the near view; shading filters
            // the unresolved part of each layer separately.
            let first_index = geometry.indices.len() as u32;
            let sampled = map_gpu::sampled_river(map, body);
            let extra = if sampled && retain_rest_mesh && !surf {
                RIVER_LENS_CELLS
            } else {
                0
            };
            let focus = ripple_focus.filter(|_| {
                !surf && matches!(declaration.kind, thrum_water_model::BodyKind::Basin { .. })
            });
            let lens_reach = geometry.inland([min, max], (body + 1) as f32, extra, surf, focus);
            if let Some(reach) = chart_reach {
                geometry.compact_chart(map, body, first_index as usize, reach + lens_reach);
            }
            geometry.draws.push(WaterDraw {
                slot: body as u32 + 1,
                spans: Default::default(),
                indices: first_index..geometry.indices.len() as u32,
                reduced_indices: None,
                river: sampled || receiver,
                lens_reach,
                is_river_body: map.river_of(body).is_some(),
                offshore: None,
            });
        }
        geometry.bodies.push((
            declaration.name.clone(),
            geometry.vertices.len() as u32 - first,
        ));
    }
    geometry.join_indices();
    geometry
}
