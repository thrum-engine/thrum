use std::mem::offset_of;

use super::*;
use crate::{Entities, Game, Light3d, Scene, Sky, Transform3d, WeatherDetail, seconds};

/// What the scene lends, with nothing in it.
const LENT: &str = "
const SHADOW_RAIN_SIZE: u32 = 1024u;
struct ViewRecord {
    view_proj: mat4x4<f32>, unjittered_view_proj: mat4x4<f32>, camera_xyz_time: vec4<f32>,
}
struct ViewAuxRecord { inverse_view_proj: mat4x4<f32>, viewport_inv_viewport: vec4<f32> }
struct DirectionalLight { direction_to_light: vec4<f32> }
struct ShadowCascades {
    eye: vec4<f32>,
    rain_view_proj: mat4x4<f32>,
    rain_metrics: vec4<f32>,
    rain_from: vec4<f32>,
    rain_state: vec4<f32>,
    weather_surface: vec4<f32>,
    weather_wind: vec4<f32>,
    weather_flash: vec4<f32>,
}
struct LateAir { transmission: vec3<f32>, scatter: vec3<f32> }
@group(0) @binding(0) var<uniform> view: ViewRecord;
@group(0) @binding(1) var<uniform> view_aux: ViewAuxRecord;
@group(1) @binding(0) var<uniform> light: DirectionalLight;
@group(1) @binding(1) var<uniform> shadows: ShadowCascades;
fn scene_storage_scale() -> f32 { return 1.0; }
fn sun_irradiance(at: vec3<f32>) -> vec3<f32> { return at; }
fn late_ambient(at: vec3<f32>, normal: vec3<f32>, open: f32) -> vec3<f32> { return normal * open; }
fn late_sunlight(at: vec3<f32>) -> vec3<f32> { return at; }
fn late_air(at: vec3<f32>, pixel: vec4<f32>) -> LateAir { return LateAir(at, pixel.xyz); }
fn rain_random(cell: vec2<i32>, seed: u32) -> vec3<f32> { return vec3(f32(cell.x), f32(cell.y), f32(seed)); }
fn rain_noise(at: vec2<f32>) -> f32 { return at.x; }
fn rain_depth(texel: vec2<i32>) -> f32 { return f32(texel.x); }
";

#[test]
fn the_shader_reads_the_record_as_it_is_written() {
    use wgpu::naga;
    let module = naga::front::wgsl::parse_str(&gpu::source(LENT)).expect("WGSL");
    let mut checked = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::empty(),
    );
    checked.validate(&module).expect("a valid shader");
    let read = |name: &str| {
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
    assert_eq!(read("Falling"), (falling.to_vec(), size_of::<Falling>()));
    let lamp = [
        offset_of!(Lamp, at_reach),
        offset_of!(Lamp, light_outer),
        offset_of!(Lamp, toward_inner),
    ];
    assert_eq!(read("Lamp"), (lamp.to_vec(), size_of::<Lamp>()));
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

/// A place with this weather and one lamp more than a picture's drops are lit by.
fn yard(weather: Weather) -> TestGame {
    Game::new("Yard")
        .scene(move |scene: &mut Scene| {
            scene.sky(Sky::clear());
            scene.weather(weather);
            scene.on_enter(|mut entities: Entities<'_>| {
                for lamp in 0..9 {
                    let light = Light3d::glow(6).lumens(100);
                    entities.spawn((Transform3d::at(lamp * 10, 2, 0), light));
                }
            });
        })
        .test()
        .expect("a game")
}

/// What a scene's airborne weather has made ready to draw: nothing until it has weather to draw.
fn drawn(rains: &Rains) -> bool {
    rains.drawn.get()
}

#[test]
fn nothing_is_made_for_the_rain_until_the_weather_turns_to_it() {
    let mut game = yard(Weather::fair());
    let (rains, _) = prepare(&game);
    assert!(!drawn(&rains));
    let turn =
        |mut weather: crate::ResMut<'_, Weather>| weather.turn_to(Weather::storm(), seconds(20));
    game.run(turn).expect("a turn");
    rains.follow(game.authority.state.resources.get::<Weather>());
    assert!(drawn(&rains), "before the first drop is down");
    for preset in [
        Weather::rainy(),
        Weather::snowy(),
        Weather::foggy(),
        Weather::dust_storm(),
        Weather::thunderstorm(),
    ] {
        let (rains, _) = prepare(&yard(preset));
        assert!(drawn(&rains));
    }
}

#[test]
fn drops_go_with_the_wind_and_the_nearest_lamps_light_them() {
    let air = thrum_land_gpu::Air {
        wind: [5.0, -2.0],
        travel: [100.0, -40.0],
        seconds: 20.0,
        gusts: [[0.0; 3]; 3],
    };
    let glow = Light3d::glow(6).lumens(100);
    let lamp = |index: u8| LightLook3d::drawn(&glow, [f32::from(index) * 10.0, 2.0, 0.0], [0.0; 3]);
    let lights: Vec<_> = (0..9).filter_map(lamp).collect();
    let snap = snapshot(Some(&Weather::rainy()), [80.0, 1.7, 0.0]);
    let falls = falling_at(
        [80.0, 1.7, 0.0],
        0.5,
        0.0,
        &snap,
        0.0,
        WeatherDetail::High,
        &air,
        &lights,
    );
    assert!(falls.goes[0] > 0.0 && falls.goes[1] < 0.0 && falls.goes[2] < 0.0);
    assert_eq!(falls.laps[3], 8);
    assert_eq!(falls.lamps[0].at_reach, [80.0, 2.0, 0.0, 6.0]);
    assert!(falls.lamps.iter().all(|lamp| lamp.at_reach[0] >= 10.0));
    for [x, y, z, side] in falls.boxes {
        assert!([x, y, z].iter().all(|axis| (0.0..side).contains(axis)));
    }
    // A step of the eye moves the box as far the other way, so the drops stay where they are.
    let on = falling_at(
        [81.0, 1.7, 0.0],
        0.5,
        0.0,
        &snap,
        0.0,
        WeatherDetail::High,
        &air,
        &lights,
    );
    let step = (falls.boxes[1][0] - on.boxes[1][0]).rem_euclid(26.0);
    assert!((step - 1.0).abs() < 1e-3, "{step}");
}
