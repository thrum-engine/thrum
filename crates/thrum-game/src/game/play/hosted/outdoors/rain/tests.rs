use std::mem::offset_of;

use super::*;
use crate::{
    Color, Entities, Entity, Game, Light3d, Query, Scene, Shown, Sky, Transform3d, WeatherDetail,
    seconds,
};

/// What the scene lends, with nothing in it.
const LENT: &str = "
const SHADOW_RAIN_SIZE: u32 = 1024u;
struct ViewRecord {
    view_proj: mat4x4<f32>, unjittered_view_proj: mat4x4<f32>, camera_xyz_time: vec4<f32>,
}
struct ViewAuxRecord { inverse_view_proj: mat4x4<f32>, viewport_inv_viewport: vec4<f32> }
struct DirectionalLight { direction_to_light: vec4<f32>, irradiance: vec4<f32> }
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
fn late_point_seen(at: vec3<f32>) -> f32 { return at.x; }
fn late_cloud(at: vec3<f32>) -> f32 { return at.y; }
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
        ("shafts fragment fallback", gpu::shafts_render_source(LENT)),
        (
            "shafts bilateral blur",
            gpu::shafts_blur_source().to_owned(),
        ),
    ] {
        let sub = naga::front::wgsl::parse_str(&wgsl).unwrap_or_else(|e| panic!("{label}: {e}"));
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

const TICK0: (SourceTick, f32) = (
    SourceTick {
        epoch: 0,
        tick: 0,
        timeline: 0,
    },
    0.0,
);

fn look_view() -> SyntheticView {
    SyntheticView::perspective(
        [0.0, 1.7, -8.0],
        [0.0, 1.4, 8.0],
        [0.0, 1.0, 0.0],
        58.0_f32.to_radians(),
        16.0 / 9.0,
        0.1,
        500.0,
    )
    .expect("view")
}

#[test]
fn blizzard_snow_dust_and_gale_rain_keep_shelter_lean_steep_while_flakes_blow_sideways() {
    let view = look_view();
    let tick = TICK0;

    // Blizzard: shelter lean stays steep (<= 0.28, >= 74 deg) while snow velocity stays wind-driven.
    let blizzard = yard(
        Weather::blizzard()
            .snow(36)
            .wind(vec3(18, 0, 5))
            .snow_cover(0.92),
    );
    let (rains, _) = prepare(&blizzard);
    let seen = rains.over(&blizzard, tick, &view).expect("blizzard view");
    let shown = seen.rain().expect("blizzard rain state");
    let snow_lean = shown.from[0].hypot(shown.from[2]) / shown.from[1];
    assert!(
        snow_lean <= SNOW_MAX_LEAN + 1e-4 && snow_lean > 0.2,
        "snow shelter lean should clamp cleanly at {SNOW_MAX_LEAN}, got {snow_lean}"
    );
    let falls = rains
        .shared
        .lock()
        .expect("lock")
        .expect("blizzard uniform");
    assert!(
        falls.snow_goes[0] > 14.0 && falls.snow_goes[1] < -1.0,
        "snowflakes must stay wind-driven: {:?}",
        falls.snow_goes
    );
    let active = gpu::active_draws(&falls);
    assert!(
        active.has(gpu::FLAG_SNOW) && active.has(gpu::FLAG_SPINDRIFT) && active.has(gpu::FLAG_VEIL),
        "blizzard must draw snow, spindrift, and veil"
    );

    // Dust storm: shelter lean stays <= 0.25 (>= 76 deg).
    let dust = yard(Weather::dust_storm().wind(vec3(19, 0, 5)));
    let (rains, _) = prepare(&dust);
    let seen = rains.over(&dust, tick, &view).expect("dust view");
    let shown = seen.rain().expect("dust rain state");
    let dust_lean = shown.from[0].hypot(shown.from[2]) / shown.from[1];
    assert!(
        dust_lean <= DUST_MAX_LEAN + 1e-4 && dust_lean > 0.2,
        "dust shelter lean should clamp cleanly at {DUST_MAX_LEAN}, got {dust_lean}"
    );
    let falls = rains.shared.lock().expect("lock").expect("dust uniform");
    assert!(gpu::active_draws(&falls).has(gpu::FLAG_SAND));

    // Gale rainstorm: shelter lean stays <= 0.55 (>= 61 deg) while rain velocity stays wind-driven.
    let gale = yard(Weather::storm().rain(36).wind(vec3(24, 0, 8)));
    let (rains, _) = prepare(&gale);
    let seen = rains.over(&gale, tick, &view).expect("gale view");
    let shown = seen.rain().expect("gale rain state");
    let rain_lean = shown.from[0].hypot(shown.from[2]) / shown.from[1];
    assert!(
        rain_lean <= RAIN_MAX_LEAN + 1e-4 && rain_lean > 0.5,
        "rain shelter lean should clamp cleanly at {RAIN_MAX_LEAN}, got {rain_lean}"
    );
    let falls = rains.shared.lock().expect("lock").expect("gale uniform");
    assert!(
        falls.goes[0] > 9.0,
        "rain velocity stays wind-driven: {:?}",
        falls.goes
    );
}

#[test]
fn shelter_stays_active_for_settled_snow_wetness_and_dust_but_off_when_clear_and_dry() {
    let view = look_view();
    let tick = TICK0;

    // Clear dry weather: no shelter map, nothing attached.
    for preset in [Weather::clear(), Weather::fair()] {
        let game = yard(preset);
        let (rains, _) = prepare(&game);
        let seen = rains.over(&game, tick, &view).expect("clear view");
        assert!(seen.rain().is_none(), "dry clear weather stays off");
        assert!(!drawn(&rains), "drawer stays unattached when clear and dry");
    }

    // Settled snow, lingering wetness, and calm dust keep shelter_active true.
    for weather in [
        Weather::clear().wind(vec3(0, 0, 0)).snow_cover(0.88),
        Weather::clear().wind(vec3(0, 0, 0)).wetness(0.5),
        Weather::clear().wind(vec3(0, 0, 0)).dust(0.25),
    ] {
        let game = yard(weather);
        let (rains, _) = prepare(&game);
        let seen = rains
            .over(&game, tick, &view)
            .expect("surface weather view");
        let shown = seen.rain().expect("surface weather activates shelter");
        assert!(
            shown.shelter_active,
            "shelter_active must stay true for settled surface weather"
        );
    }
}

#[test]
fn lightning_bolt_and_surface_flash_fire_in_lockstep_from_frame_zero() {
    let view = look_view();
    let tick = TICK0;
    let mut storm = Weather::storm().rain(28).wetness(0.9);
    storm.strike_lightning(vec3(4, 0, 32));
    let mut game = yard(storm);
    let (rains, _) = prepare(&game);
    assert!(
        drawn(&rains),
        "frame-0 lightning must attach drawer upfront"
    );

    let seen = rains.over(&game, tick, &view).expect("strike view");
    let shown = seen.rain().expect("strike rain");
    let falls = rains.shared.lock().expect("lock").expect("strike uniform");
    let active = gpu::active_draws(&falls);
    assert!(shown.flash[3] > BOLT_MIN_INTENSITY);
    assert_eq!(falls.bolt, shown.flash);
    assert_eq!(falls.bolt_meta[1], 1);
    assert!(active.has(gpu::FLAG_BOLT) && active.has(gpu::FLAG_VEIL));

    // Once the strike ends, both Rain::flash and FLAG_BOLT turn off together.
    game.step_for(seconds(0.5)).expect("step past strike");
    let seen = rains.over(&game, tick, &view).expect("post-strike view");
    let shown = seen.rain().expect("post-strike rain");
    let falls = rains
        .shared
        .lock()
        .expect("lock")
        .expect("post-strike uniform");
    let active = gpu::active_draws(&falls);
    assert_eq!(shown.flash[3], 0.0);
    assert_eq!(falls.bolt[3], 0.0);
    assert_eq!(falls.bolt_meta[1], 0);
    assert!(!active.has(gpu::FLAG_BOLT));
}

#[test]
fn calm_freeze_melt_and_sunlit_winter_skip_airborne_pass_and_dimmed_lamps_are_excluded() {
    let view = look_view();
    let tick = TICK0;

    // Calm freeze/melt (wind = 5, snow_cover = 0.28, ice = 0.52) keeps surface shelter active
    // while leaving the airborne pass `None` (zero wasted falling-rain draw).
    let freeze_melt = yard(
        Weather::clear()
            .temperature(-6)
            .wind(vec3(5, 0, 1))
            .ice(0.52)
            .snow_cover(0.28)
            .wetness(0.55),
    );
    let (rains, _) = prepare(&freeze_melt);
    let seen = rains
        .over(&freeze_melt, tick, &view)
        .expect("freeze_melt view");
    assert!(
        seen.rain().expect("surface weather").shelter_active,
        "freeze_melt must keep surface shelter active"
    );
    assert!(
        rains.shared.lock().expect("lock").is_none(),
        "calm freeze_melt must not produce an airborne pass uniform"
    );

    // Calm sunlit winter snowpack (wind = 5, snow_cover = 0.92) also skips spindrift/airborne pass.
    let sunlit_snow = yard(
        Weather::fair()
            .cover(0.15)
            .temperature(-5)
            .wind(vec3(5, 0, 1))
            .snow_cover(0.92)
            .ice(0.55),
    );
    let (rains, _) = prepare(&sunlit_snow);
    let seen = rains
        .over(&sunlit_snow, tick, &view)
        .expect("sunlit winter view");
    assert!(seen.rain().expect("snowpack").shelter_active);
    assert!(
        rains.shared.lock().expect("lock").is_none(),
        "calm sunlit winter must not emit floating spindrift cards"
    );

    // Dimmed lamps (strength = 0) are excluded from `Falling::laps.w` via both `Shown<Light3d>`
    // frame dressing and direct light filtering.
    let mut dimmed_scene = Game::new("Dimmed")
        .scene(|scene: &mut Scene| {
            scene.sky(Sky::clear());
            scene.weather(Weather::rainy());
            scene.on_enter(|mut entities: Entities<'_>| {
                for x in [0, 6, 12] {
                    entities.spawn((Transform3d::at(x, 3, 0), Light3d::glow(12).lumens(2200)));
                }
            });
            scene.each_frame(
                |lamps: Query<'_, Entity, crate::With<Light3d>>, mut shown: Shown<'_, Light3d>| {
                    for lamp in &lamps {
                        shown.of(lamp).strength(0.0);
                    }
                },
            );
        })
        .test()
        .expect("dimmed scene");
    dimmed_scene.screen().picture(true).expect("picture");
    let (rains, _) = prepare(&dimmed_scene);
    rains
        .over(&dimmed_scene, tick, &view)
        .expect("dimmed rain view");
    let falls = rains.shared.lock().expect("lock").expect("rain uniform");
    assert_eq!(
        falls.laps[3], 0,
        "dimmed lamps with strength = 0 must be excluded from Falling::laps.w"
    );

    // Also verify negligible reach, near-zero lumens, and black lamps are excluded while active lamps sort nearest-first.
    let air = thrum_land_gpu::Air {
        wind: [4.0, 0.0],
        travel: [20.0, 0.0],
        seconds: 5.0,
        gusts: [[0.0; 3]; 3],
    };
    let mut zero_lum = LightLook3d::drawn(
        &Light3d::point(Color::WHITE, 12).lumens(500),
        [1.0, 2.0, 0.0],
        [0.0; 3],
    )
    .expect("lamp");
    zero_lum.lumens = 0.0;
    let mut tiny_lum = LightLook3d::drawn(
        &Light3d::point(Color::WHITE, 12).lumens(500),
        [1.5, 2.0, 0.0],
        [0.0; 3],
    )
    .expect("lamp");
    tiny_lum.lumens = 0.005;
    let mut tiny_reach = LightLook3d::drawn(
        &Light3d::point(Color::WHITE, 12).lumens(500),
        [2.0, 2.0, 0.0],
        [0.0; 3],
    )
    .expect("lamp");
    tiny_reach.reach = 0.2;
    let black = LightLook3d::drawn(
        &Light3d::point(Color::rgb(0.0, 0.0, 0.0), 12).lumens(500),
        [2.5, 2.0, 0.0],
        [0.0; 3],
    )
    .expect("black lamp");
    let far_lit = LightLook3d::drawn(
        &Light3d::point(Color::WHITE, 10).lumens(800),
        [18.0, 2.0, 0.0],
        [0.0; 3],
    )
    .expect("far lamp");
    let near_lit = LightLook3d::drawn(
        &Light3d::point(Color::WHITE, 10).lumens(800),
        [3.0, 2.0, 0.0],
        [0.0; 3],
    )
    .expect("near lamp");

    let snap = snapshot(Some(&Weather::rainy()), [0.0, 1.7, 0.0]);
    let all_off = falling_at(
        [0.0, 1.7, 0.0],
        0.5,
        0.0,
        &snap,
        0.0,
        WeatherDetail::High,
        &air,
        &[zero_lum, tiny_lum, tiny_reach, black],
    );
    assert_eq!(all_off.laps[3], 0);

    let mixed = falling_at(
        [0.0, 1.7, 0.0],
        0.5,
        0.0,
        &snap,
        0.0,
        WeatherDetail::High,
        &air,
        &[far_lit, zero_lum, tiny_reach, black, near_lit, tiny_lum],
    );
    assert_eq!(mixed.laps[3], 2);
    assert_eq!(mixed.lamps[0].at_reach[0], 3.0);
    assert_eq!(mixed.lamps[1].at_reach[0], 18.0);
}

#[test]
fn quality_tier_budgets_scale_progressively_from_low_to_ultra() {
    assert_eq!(tier_budget(WeatherDetail::Low), (44, 12));
    assert_eq!(tier_budget(WeatherDetail::Medium), (55, 14));
    assert_eq!(tier_budget(WeatherDetail::High), (82, 16));
    assert_eq!(tier_budget(WeatherDetail::Ultra), (100, 20));
}

#[test]
fn melt_tapers_smoothly_to_zero_as_final_snow_and_ice_clear() {
    // Sub-zero or completely bare ground has zero active melt.
    assert_eq!(
        snapshot(
            Some(&Weather::clear().temperature(-2).snow_cover(0.5)),
            [0.0; 3]
        )
        .melt,
        0.0
    );
    assert_eq!(
        snapshot(
            Some(&Weather::clear().temperature(14).snow_cover(0.0).ice(0.0)),
            [0.0; 3]
        )
        .melt,
        0.0
    );

    // Warm thaw across the former 0.01 cliff tapers monotonically and C1-smoothly down to 0.0,
    // while reaching full 1.0 plateau by 0.14 so freeze/thaw scenes (snow = 0.32) stay unchanged.
    let samples = [
        0.0_f32, 0.005, 0.009, 0.01, 0.011, 0.02, 0.04, 0.07, 0.10, 0.14, 0.15, 0.32,
    ];
    let snow_melts: Vec<f32> = samples
        .iter()
        .map(|&s| {
            snapshot(
                Some(&Weather::clear().temperature(14).snow_cover(s).ice(0.0)),
                [0.0; 3],
            )
            .melt
        })
        .collect();
    for pair in snow_melts.windows(2) {
        assert!(
            pair[1] >= pair[0],
            "melt must be monotonically non-decreasing: {snow_melts:?}"
        );
    }
    // No abrupt jump across snow_cover = 0.01 (0.009 -> 0.011).
    let step_across_001 = (snow_melts[4] - snow_melts[2]).abs();
    assert!(
        step_across_001 < 0.01,
        "melt must be continuous across snow_cover = 0.01, got jump {step_across_001}: {snow_melts:?}"
    );
    assert!(
        snow_melts[1] > 0.0 && snow_melts[1] < 0.02,
        "melt at snow_cover = 0.005 should be a gentle tail, got {}",
        snow_melts[1]
    );
    assert_eq!(snow_melts[9], 1.0, "melt at snow_cover = 0.14 reaches 1.0");
    assert_eq!(snow_melts[10], 1.0, "melt at snow_cover = 0.15 stays 1.0");
    assert_eq!(snow_melts[11], 1.0, "melt at snow_cover = 0.32 stays 1.0");

    // Ice cover alone tapers identically.
    let ice_melts: Vec<f32> = samples
        .iter()
        .map(|&i| {
            snapshot(
                Some(&Weather::clear().temperature(14).snow_cover(0.0).ice(i)),
                [0.0; 3],
            )
            .melt
        })
        .collect();
    assert_eq!(ice_melts, snow_melts);
}

#[test]
fn autumn_leaves_are_suppressed_in_snow_and_freezing_winter() {
    let view = look_view();
    let tick = TICK0;
    let windy_land = |weather: Weather| {
        Game::new("Valley")
            .scene(move |scene: &mut Scene| {
                scene.sky(Sky::clear());
                scene.weather(weather);
                scene.ground(crate::Terrain::shaped(64, 1, |_, _| crate::Num::ZERO));
            })
            .test()
            .expect("valley game")
    };

    // Warm windy autumn valley drives tumbling leaves.
    let autumn = windy_land(
        Weather::windy()
            .temperature(14)
            .wind(vec3(15, 0, 3))
            .snow_cover(0.0),
    );
    let (rains, _) = prepare(&autumn);
    rains.over(&autumn, tick, &view).expect("autumn view");
    let falls = rains.shared.lock().expect("lock").expect("autumn uniform");
    assert!(
        falls.medium[3] > 0.3 && gpu::active_draws(&falls).has(gpu::FLAG_LEAVES),
        "warm windy valley should emit leaves: {}",
        falls.medium[3]
    );

    // Blizzard, light snow, and freezing snowpack emit zero autumn leaves.
    for winter in [
        Weather::blizzard()
            .snow(36)
            .temperature(-10)
            .wind(vec3(18, 0, 5))
            .snow_cover(0.92),
        Weather::snowy()
            .snow(10)
            .temperature(-1)
            .wind(vec3(14, 0, 2))
            .snow_cover(0.05),
        Weather::clear()
            .temperature(-4)
            .wind(vec3(16, 0, 0))
            .snow_cover(0.40),
    ] {
        let game = windy_land(winter);
        let (rains, _) = prepare(&game);
        rains.over(&game, tick, &view).expect("winter view");
        let falls = rains.shared.lock().expect("lock");
        if let Some(falls) = falls.as_ref() {
            assert_eq!(
                falls.medium[3], 0.0,
                "winter weather must suppress leaf_drive completely"
            );
            assert!(
                !gpu::active_draws(falls).has(gpu::FLAG_LEAVES),
                "winter weather must never draw autumn leaves"
            );
        }
    }
}

#[test]
fn snow_and_spindrift_budgets_stay_lean_and_respect_calm_wind_gate() {
    assert_eq!(gpu::SNOW_MOST, [8_500, 10_000, 10_000, 1_500]);
    assert!(gpu::SNOW_MOST.into_iter().sum::<u32>() <= 30_000);

    let view = look_view();
    let tick = TICK0;

    // Steady windy snowfall drives both snowflakes and spindrift.
    let steady = yard(
        Weather::snowy()
            .snow(18)
            .wind(vec3(9, 0, 3))
            .snow_cover(0.60),
    );
    let (rains, _) = prepare(&steady);
    rains.over(&steady, tick, &view).expect("steady snow view");
    let falls = rains
        .shared
        .lock()
        .expect("lock")
        .expect("steady snow uniform");
    let active = gpu::active_draws(&falls);
    assert!(
        active.has(gpu::FLAG_SNOW) && active.has(gpu::FLAG_SPINDRIFT) && active.has(gpu::FLAG_VEIL),
        "steady windy snowfall should draw snow, spindrift, and veil"
    );

    // Calm snowfall below spindrift wind threshold draws falling snow without ground spindrift.
    let calm_snow = yard(
        Weather::snowy()
            .snow(14)
            .wind(vec3(4, 0, 1))
            .snow_cover(0.75),
    );
    let (rains, _) = prepare(&calm_snow);
    rains.over(&calm_snow, tick, &view).expect("calm snow view");
    let falls = rains
        .shared
        .lock()
        .expect("lock")
        .expect("calm snow uniform");
    let active = gpu::active_draws(&falls);
    assert!(active.has(gpu::FLAG_SNOW));
    assert!(
        !active.has(gpu::FLAG_SPINDRIFT),
        "calm snow below 7.5 m/s must keep spindrift off"
    );

    // Dry snowpack with moderate wind (9.5 m/s) stays below the gale spindrift gate (11.5 m/s),
    // while true gale wind (14 m/s) over snowpack activates the airborne spindrift pass.
    let moderate_dry = yard(
        Weather::fair()
            .temperature(-5)
            .wind(vec3(9, 0, 3))
            .snow_cover(0.70),
    );
    let (rains, _) = prepare(&moderate_dry);
    rains
        .over(&moderate_dry, tick, &view)
        .expect("moderate dry snowpack");
    assert!(
        rains.shared.lock().expect("lock").is_none(),
        "moderate 9.5 m/s wind over dry snowpack must stay below the 11.5 m/s spindrift gate"
    );

    let gale_dry = yard(
        Weather::fair()
            .temperature(-5)
            .wind(vec3(14, 0, 2))
            .snow_cover(0.70),
    );
    let (rains, _) = prepare(&gale_dry);
    rains
        .over(&gale_dry, tick, &view)
        .expect("gale dry snowpack");
    assert!(
        rains.shared.lock().expect("lock").is_some(),
        "gale 14 m/s wind over snowpack must activate the airborne spindrift pass"
    );
}

#[test]
fn lightning_strike_pulses_through_three_return_strokes_on_one_channel() {
    let view = look_view();
    let tick = TICK0;
    let mut storm = Weather::thunderstorm().rain(30).wetness(0.9);
    storm.strike_lightning(vec3(10, 0, 36));
    let mut game = yard(storm);
    let (rains, _) = prepare(&game);

    let mut channel_seed = None;
    let mut flash = Vec::new();
    for _ in 0..14 {
        let seen = rains.over(&game, tick, &view).expect("strike view");
        let shown = seen.rain().expect("strike rain");
        let falls = rains.shared.lock().expect("lock").expect("strike uniform");
        assert_eq!(falls.bolt, shown.flash);
        if falls.bolt[3] > BOLT_MIN_INTENSITY {
            let expected = *channel_seed.get_or_insert(falls.bolt_meta[0]);
            assert_eq!(
                falls.bolt_meta[0], expected,
                "return strokes must reuse the exact same bolt channel seed"
            );
            assert_eq!(falls.bolt_meta[1], 1);
            assert!(gpu::active_draws(&falls).has(gpu::FLAG_BOLT));
        }
        flash.push(falls.bolt[3]);
        game.step_ticks(1).expect("step one tick");
    }

    assert!(channel_seed.is_some(), "expected an active bolt channel");
    // Primary spike -> deep dark valley -> 2nd return-stroke re-flash -> valley -> 3rd flicker -> crisp cutoff.
    assert!(flash[0] >= 0.98, "primary stroke peak: {flash:?}");
    assert!(flash[3] <= 0.10, "primary dark valley: {flash:?}");
    assert!(flash[4] <= 0.10, "primary dark valley: {flash:?}");
    assert!(
        flash[5] >= 0.88 && flash[5] > flash[4] + 0.75,
        "2nd return-stroke re-flash: {flash:?}"
    );
    assert!(flash[7] <= 0.12, "2nd stroke valley: {flash:?}");
    assert!(
        flash[8] >= 0.50 && flash[8] > flash[7] + 0.35,
        "3rd flutter stroke peak: {flash:?}"
    );
    assert_eq!(
        flash[11], 0.0,
        "strike must cut cleanly to zero by 0.175 s: {flash:?}"
    );
    assert_eq!(
        flash[12], 0.0,
        "strike must remain off after 0.19 s: {flash:?}"
    );
}
