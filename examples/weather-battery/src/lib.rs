//! Comprehensive Thrum SDK weather test battery covering every weather state, physical
//! environmental interaction, and continuous transition in one valley scene.
//!
//! Modes (`Battery::mode`):
//! - `0`: Clear sunny day (baseline dry materials, crisp shadows, clear water)
//! - `1`: Overcast closed deck (diffuse skylight, muted wind-rippled water)
//! - `2`: Wind & dust/sandstorm (blowing sand streamers, leaves, bending grass, choppy water, windsock)
//! - `3`: Fog & mist (ground mist, volumetric Sun shafts through trees, glowing streetlamp cones)
//! - `4`: Rainstorm (slanted rain, splashes, dry/wet shed shelter, eave drips, runoff rivulets, puddles)
//! - `5`: Thunderstorm & lightning (moody storm, deterministic forked lightning bolts & wet flash)
//! - `6`: Snow (snowfall, pillowed accumulation, wind-aligned drifts, spindrift, shelter cutoff, sparkle)
//! - `7`: Freeze & melt (lake shore-first parallax ice, rapids resisting, frozen puddles, warm thaw)
//! - `8`: Continuous transitions across Clear -> Overcast -> Rain -> Thunderstorm -> Snow/Freeze -> Thaw/Mist -> Clear
//! - `9`: Sun through moving clouds (cloud shadow transit across valley, lake & wet/dry materials)
//! - `10`: Indoors under moving clouds (windowed cabin daylight, mullion patches & bounce modulation)
//! - `11`: Nocturnal thunderstorm & lightning (pitch-dark night storm outdoors & flashing through cabin windows)
//! - `12`: Golden-hour sunbreak after rain (low amber Sun under dark storm clouds onto wet surfaces & cabin)
//! - `13`: Snow albedo bounce & winter light (low-sun cerulean shadows, ceiling bounce, and overcast flat-light)
//!
//! Views (`Battery::view`):
//! - `0`: Holistic valley view (with subtle orbital drift when `animate` is true)
//! - `1`: Close-up POI A tailored to the active mode
//! - `2`: Close-up POI B tailored to the active mode

pub mod rules;

use rules::{
    Battery, CabinLamp, CabinLampBulb, Fire, FireLight, Lamp, LampBulb, ShedInterior, SteamWisp,
};
use thrum::{Edges, WaterDetail, WeatherDetail, prelude::*};

/// Describe the weather battery with `WeatherDetail::High`.
pub fn game() -> Game {
    game_with_detail(WeatherDetail::High)
}

/// Describe the weather battery with an explicit [`WeatherDetail`] tier.
pub fn game_with_detail(detail: WeatherDetail) -> Game {
    game_with_look(Look::standard().weather(detail))
}

/// Whether the active [`Look`] enables bounced light (and its ray-traced sky occlusion).
///
/// When bounce is disabled (`Balanced` and `Performance`), unoccluded skylight already fills the
/// open-front shed interior, so daytime hearth and porch lamp boosts scale back to preserve
/// exposure and warm dark-wood parity with `Standard (High)`.
#[derive(Resource)]
struct InteriorBounce(bool);

/// Describe the weather battery with an explicit [`Look`] quality configuration.
pub fn game_with_look(look: Look) -> Game {
    let bounce = look == look.bounce(true);
    Game::new("Weather Battery")
        .add(rules_module!(crate::rules))
        .resource(InteriorBounce(bounce))
        .look(look)
        .scene(valley)
}

/// Map a named quality preset (`"standard"`, `"balanced"`, `"performance"`, or `"ultra"`) to its
/// public [`Look`] configuration.
///
/// - `"standard"` (default): preserves full [`Look::standard`] fidelity with `detail`.
/// - `"balanced"` (60+ FPS target): keeps smooth edges, SSR wet puddles/ice, SSAO contact shadows,
///   clouds, volumetric sun shafts, falling precipitation, and parallax lake ice while shedding
///   ray-traced bounce light, planar water reflections, and lamp shadow maps.
/// - `"performance"` (weaker devices / 90-120 FPS goal): lightweight [`Look::plain`] base with
///   smooth edges, bloom disabled, and [`WeatherDetail::Low`] across all weather systems.
/// - `"ultra"`: maximum [`WeatherDetail::Ultra`] and [`WaterDetail::Fine`] fidelity.
pub fn look_for_preset(preset: &str, detail: WeatherDetail) -> Look {
    match preset.trim().to_ascii_lowercase().as_str() {
        "balanced" => Look::standard()
            .weather(WeatherDetail::Medium)
            .water(WaterDetail::Simple)
            .bounce(false)
            .lamp_shadows(false),
        "performance" => Look::plain()
            .edges(Edges::Smooth)
            .bloom(0.0)
            .weather(WeatherDetail::Low),
        "ultra" => Look::standard()
            .weather(WeatherDetail::Ultra)
            .water(WaterDetail::Fine),
        _ => Look::standard().weather(detail),
    }
}

fn valley(scene: &mut Scene<Battery>) {
    scene.sky(Sky::clear().sun(28.0, 210.0));
    scene.ground(rules::land().on(rules::GROUND));
    scene.weather(Weather::clear());
    scene.camera(Camera3d::looking_at([8.0, 4.4, -14.0], [-1.0, 1.4, 8.0]).fov(58.0));
    scene.on_enter((
        rules::setup_weather,
        rules::build,
        rules::light,
        rules::populate,
    ));
    scene.rules((
        rules::drive_weather,
        rules::drown_fires,
        rules::drift_river_leaves,
        rules::blow_windsock,
    ));
    scene.each_frame((
        sky,
        watch,
        glow_fires,
        glow_lamps,
        glow_cabin_lamp,
        shade_shed_interior,
    ));
}

/// Smoothly interpolate between `a` and `b` using a C1 smoothstep ramp over `[t0, t1]`.
fn smooth_lerp(a: f32, b: f32, t: f32, t0: f32, t1: f32) -> f32 {
    let u = ((t - t0) / (t1 - t0)).clamp(0.0, 1.0);
    let s = u * u * (3.0 - 2.0 * u);
    a + (b - a) * s
}

/// Scenario lighting defaults: `[sun_elevation_deg, sun_bearing_deg, haze]`.
fn lighting_for(place: &Battery, elapsed: f32) -> (f32, f32, f32) {
    let (default_sun, bearing, haze) = match place.mode {
        0 => (36.0, 220.0, 0.10), // Clear crisp afternoon
        1 => (26.0, 200.0, 0.18), // Overcast diffuse
        2 => (24.0, 245.0, 0.32), // Wind & ochre sandstorm
        3 => {
            if place.view == 2 || place.phase >= 1 {
                (-4.0, 215.0, 0.36) // True twilight dusk so streetlamp & porch fog cones glow
            } else if place.view == 1 {
                (19.0, 204.0, 0.28) // Golden low Sun over low ridge saddle behind western pines for shafts
            } else {
                (18.0, 218.0, 0.28) // Golden low Sun behind western pines for volumetric shafts
            }
        }
        4 => (22.0, 235.0, 0.22), // Heavy rainstorm
        5 => (6.0, 215.0, 0.24),  // Moody twilight thunderstorm so HDR lightning pops cleanly
        6 => {
            if place.phase == 2 || (place.view == 2 && place.phase == 0) {
                (22.0, 215.0, 0.10) // Crisp sunlit winter morning for snowdrifts & micro-sparkle
            } else if place.phase == 1 {
                (14.0, 225.0, 0.30) // Fierce blizzard spindrift
            } else {
                (18.0, 205.0, 0.20) // Steady snowfall
            }
        }
        7 => match place.phase {
            0 => (22.0, 205.0, 0.14), // Partial freeze (shore frozen, deep & rapids open)
            1 => (25.0, 200.0, 0.12), // Deep freeze (thick parallax ice + light snow)
            _ => (32.0, 225.0, 0.16), // Warm spring thaw (glossy meltwater pools)
        },
        9 => (32.0, 215.0, 0.14), // Crisp broken-cumulus cloud-shadow transit
        10 => (26.0, 210.0, 0.14), // Sun angled directly into cabin south/west picture windows
        11 => (-18.0, 215.0, 0.28), // True pitch-dark nocturnal thunderstorm
        12 => (17.5, 165.0, 0.14), // Low golden-hour SSE Sun slicing unobstructed under dark NW storm clouds
        13 => match place.phase {
            0 => (24.0, 212.0, 0.10), // Crisp winter Sun clearing southwest ridge for sunlit snow crests, blue shadows & cabin ceiling bounce
            _ => (22.0, 210.0, 0.24), // Diffuse overcast winter flat-light
        },
        // Mode 8: Smooth 20-second transition cycle with C1-continuous Sun & haze ramps.
        _ => {
            let t = elapsed.clamp(0.0, 20.0);
            let (sun, haze) = if t < 1.8 {
                (36.0, 0.10)
            } else if t < 4.8 {
                (
                    smooth_lerp(36.0, 18.0, t, 1.8, 4.8),
                    smooth_lerp(0.10, 0.18, t, 1.8, 4.8),
                )
            } else if t < 7.6 {
                (
                    smooth_lerp(18.0, 15.0, t, 4.8, 7.6),
                    smooth_lerp(0.18, 0.24, t, 4.8, 7.6),
                )
            } else if t < 11.8 {
                (15.0, 0.24)
            } else if t < 16.0 {
                (
                    smooth_lerp(15.0, 22.0, t, 11.8, 16.0),
                    smooth_lerp(0.24, 0.16, t, 11.8, 16.0),
                )
            } else {
                (
                    smooth_lerp(22.0, 36.0, t, 16.0, 18.8),
                    smooth_lerp(0.16, 0.10, t, 16.0, 18.8),
                )
            };
            (sun, 218.0, haze)
        }
    };
    let sun = if place.sun != 0 {
        place.sun as f32
    } else {
        default_sun
    };
    (sun, bearing, haze)
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn sky(place: Res<'_, Battery>, frame: Frame<'_>, mut sky: Screen<'_, Sky>) {
    let (sun, bearing, haze) = lighting_for(&place, frame.seconds());
    *sky = Sky::clear().sun(sun, bearing).haze(haze);
}

/// Pick holistic (view 0) or scenario-specific close-up POIs (view 1 and view 2).
fn camera_for(place: &Battery, elapsed: f32) -> ([f32; 3], [f32; 3], f32) {
    let sway = if place.animate {
        (elapsed * 0.24).sin()
    } else {
        0.0
    };
    match (place.mode, place.view) {
        // Holistic valley overview framing shed, yard, ramp, pier, lake, river mouth, cliffs, and woods.
        (5 | 11, 0) => (
            // Thunderstorm (twilight & nocturnal) holistic: dramatic angle showing sky, valley, wet yard, and bolts over lake.
            [5.0 + sway * 1.4, 2.5, -13.5],
            [-1.5, 3.6, 22.0],
            64.0,
        ),
        (7, 0) => (
            // Freeze/melt holistic: elevated overlook framing pier, shallow cove, deep lake, and river mouth.
            [-5.5 + sway * 2.0, 4.6, 6.0],
            [6.5, -0.2, 27.0],
            60.0,
        ),
        // --- Mode 9 (Sun Through Moving Clouds) ---
        (9, 0) => ([8.5 + sway * 1.6, 5.4, -14.5], [-1.5, 1.1, 14.0], 62.0), // Valley & lake cloud-shadow sweep
        (9, _) => ([4.2, 1.85, 0.6], [-4.2, 1.25, -5.0], 56.0), // Yard materials under sweeping cloud shadow

        // --- Shared Windowed Cabin Wide Interior (Modes 10, 11, 12, 13) ---
        (10, 0) | (11 | 12, 2..) | (13, 1) => ([2.45, 2.75, -22.75], [-0.8, 2.35, -18.5], 66.0),
        // --- Mode 10 (Indoors Under Moving Clouds) Close-Up Material Probes & Bounce ---
        (10, _) => ([-1.55, 2.55, -22.25], [2.4, 2.35, -19.8], 56.0),

        // --- Mode 12 (Golden-Hour Sunbreak After Rain) ---
        (12, 0) => ([11.5 + sway * 1.4, 4.2, 16.5], [-5.0, 2.2, -5.0], 62.0), // SE valley overlook framing sunlit wet yard/shed against dark NW thunderhead
        (12, 1) => ([3.6, 1.75, -0.4], [-3.8, 1.15, -5.0], 56.0), // Wet puddles, steel, stone & golden backlit rain

        // --- Modes 6 & 13 (Sunlit Snow Drifts, Blue Shadows & Micro-Sparkle) ---
        (6, 2..) | (13, 0) => ([-1.5, 2.15, 2.5], [-12.5, 2.4, 13.0], 56.0),
        // --- Mode 13 (Snow Albedo Bounce & Winter Light) ---
        (13, 2..) => ([7.5, 3.8, -14.0], [-1.2, 0.8, 10.0], 58.0), // Overcast winter flat-light valley

        (_, 0) => ([7.5 + sway * 2.2, 3.8, -14.0], [-1.2, 0.8, 10.0], 58.0),

        // --- Mode 0 (Clear) POIs ---
        (0, 1) => ([4.2, 1.65, 0.6], [-4.2, 1.25, -5.0], 56.0), // Dry grass, stone, slate, steel, shed & hearth
        (0, _) => ([-1.8, 1.85, 12.6], [5.8, -0.1, 23.0], 56.0), // Pier, shoreline sand & clear lake (clear of pole)

        // --- Mode 1 (Overcast) POIs ---
        (1, 1) => ([3.4, 1.80, -0.6], [-4.8, 1.45, -5.2], 56.0), // Diffuse overcast lighting on shed & yard
        (1, _) => ([4.5, 2.2, 5.5], [8.0, 5.5, 28.0], 62.0), // Cloud deck & muted lake reflection

        // --- Mode 2 (Wind/Sand) POIs ---
        (2, 1) => ([12.0, 1.9, 6.2], [4.6, 0.35, 22.5], 58.0), // Wind-swept sandy riverbank, saltating sand ribbons, bending shore grass & choppy lake (clear of pole & pine)
        (2, _) => ([2.8, 2.05, -0.8], [-5.2, 2.15, -6.2], 56.0), // Shed leeward shelter & horizontal fluttering windsock

        // --- Mode 3 (Fog/Mist) POIs ---
        (3, 1) => ([-5.5, 1.85, -0.4], [-12.0, 4.4, 13.5], 56.0), // Unobstructed look through western pines into 19 deg / 204 deg Sun shafts over ridge saddle
        (3, _) => ([6.4, 1.75, 0.6], [-1.8, 2.35, -6.0], 58.0), // Dusk streetlamp & porch lantern fog cones + shed wall shelter check

        // --- Mode 4 (Rain) POIs ---
        (4, 2..) => ([0.4, 2.85, -1.8], [-2.4, 0.25, 2.4], 60.0), // Elevated down across wet terrace puddles & entire 19 deg stone runoff ramp

        // --- Modes 5 & 11 (Thunderstorm / Nocturnal Storm) Wet Yard & Bolt Close-Up ---
        (5 | 11, 1) => ([-0.8, 1.75, -2.0], [2.0, 9.0, 36.0], 66.0),

        // --- Mode 7 (Freeze/Melt) POIs ---
        (7, 1) => ([0.8, 2.45, 15.2], [6.5, -0.35, 22.8], 56.0), // Oblique pier look-down onto cove ice sheet, fractures & open river mouth
        (7, _) => ([2.8, 1.85, -0.4], [-2.2, 0.72, -4.6], 52.0), // Flat stone/slate terrace puddles freezing vs thawing + hoarfrost

        // --- Shared shed shelter boundary & indoor-vs-outdoor fire POI ---
        // Covers (4, 1) Rain shelter, (5, 2) Storm shelter, (6, 1) Snow shelter, and (8, 1) Transitions.
        (5, _) | (_, 1) => ([3.4, 1.90, -1.0], [-4.4, 1.45, -5.2], 58.0),

        // --- Mode 8 (Transitions) lake & pier overview POI ---
        (_, _) => ([-1.8, 2.25, 12.6], [7.0, -0.1, 24.5], 58.0),
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn watch(place: Res<'_, Battery>, frame: Frame<'_>, mut camera: Screen<'_, Camera3d>) {
    let (eye, to, fov) = camera_for(&place, frame.seconds());
    *camera = Camera3d::looking_at(eye, to).fov(fov);
}

/// Realistic streetlamp and porch-lantern switching factor (`0.0..=1.0`).
///
/// Turns lamps off in bright daylight modes (skipping lamp shadow maps and per-pixel shading) and
/// ramps them smoothly on for storms, blizzards, and dusk/night scenes.
fn lamp_on_for(place: &Battery, elapsed: f32) -> f32 {
    let (sun, _, _) = lighting_for(place, elapsed);
    if sun < 10.0 {
        return 1.0;
    }
    match place.mode {
        0..=3 | 7 | 9 | 10 | 12 | 13 => 0.0,
        4 | 5 | 11 => 1.0,
        6 => {
            if place.phase != 2 && !(place.view == 2 && place.phase == 0) {
                1.0
            } else {
                0.0
            }
        }
        _ => {
            let t = elapsed.clamp(0.0, 20.0);
            if t < 3.8 {
                0.0
            } else if t < 5.5 {
                smooth_lerp(0.0, 1.0, t, 3.8, 5.5)
            } else if t < 11.5 {
                1.0
            } else if t < 13.5 {
                smooth_lerp(1.0, 0.0, t, 11.5, 13.5)
            } else {
                0.0
            }
        }
    }
}

/// Deep-night photometric attenuation for outdoor streetlamps, porch lantern, and hearth fire
/// when `sun < -10 deg`, keeping dusk (`Mode 3` at `-4 deg`) and twilight (`Mode 5` at `+6 deg`)
/// 100% unchanged while preventing `-18 deg` night auto-exposure from blowing out the yard and shed.
fn deep_night_scale(sun: f32, floor: f32) -> f32 {
    if sun >= -10.0 {
        1.0
    } else {
        smooth_lerp(1.0, floor, -sun, 10.0, 14.0)
    }
}

/// Daytime exposure compensation multiplier for the sheltered shed hearth fire.
///
/// Keeps dusk/night photometry untouched (`sun <= 0.0`), compensates for ray-traced sky occlusion
/// under the shed roof when `bounce` is enabled (`Standard`/`Ultra`), and dials back sharply when
/// `bounce` is off (`Balanced`/`Performance`) so unoccluded sky ambient does not wash out the shed.
fn hearth_day_boost(sun: f32, bounce: bool) -> f32 {
    if bounce {
        if sun <= 8.0 {
            smooth_lerp(1.0, 48.0, sun, 0.0, 8.0)
        } else {
            smooth_lerp(48.0, 110.0, sun, 8.0, 15.0)
        }
    } else if sun <= 8.0 {
        smooth_lerp(1.0, 5.5, sun, 0.0, 8.0)
    } else {
        smooth_lerp(5.5, 10.0, sun, 8.0, 15.0)
    }
}

/// Keep shed interior baked sky-occlusion linings hidden when ray-traced bounce is active (or at
/// dusk/night), and show them in daylight when bounce is disabled so `Balanced` and `Performance`
/// preserve `Standard (High)`'s rich dark-wood warmth rather than washing out under unoccluded sky.
#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn shade_shed_interior(
    place: Res<'_, Battery>,
    interior: Res<'_, InteriorBounce>,
    frame: Frame<'_>,
    panels: Query<'_, (Entity, &ShedInterior)>,
    mut models: Shown<'_, Model>,
) {
    let (sun, _, _) = lighting_for(&place, frame.seconds());
    let hide = interior.0 || sun <= 0.0;
    for (entity, panel) in &panels {
        if hide {
            models.of(entity).hide();
        } else {
            let _ = panel.is_brick;
        }
    }
}

/// Daytime exposure compensation multiplier for the shed porch lantern.
fn porch_day_boost(sun: f32, bounce: bool) -> f32 {
    if bounce {
        if sun <= 8.0 {
            smooth_lerp(1.0, 32.0, sun, 0.0, 8.0)
        } else {
            smooth_lerp(32.0, 65.0, sun, 8.0, 15.0)
        }
    } else if sun <= 8.0 {
        smooth_lerp(1.0, 2.5, sun, 0.0, 8.0)
    } else {
        smooth_lerp(2.5, 4.5, sun, 8.0, 15.0)
    }
}

/// Flicker campfires and show rising steam wisps off an actively rain-quenched outdoor firepit.
#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn glow_fires(
    place: Res<'_, Battery>,
    interior: Res<'_, InteriorBounce>,
    frame: Frame<'_>,
    fires: Query<'_, (Entity, &Fire)>,
    fire_lights: Query<'_, (Entity, &FireLight)>,
    wisps: Query<'_, (Entity, &SteamWisp)>,
    mut lights: Shown<'_, Light3d>,
    mut models: Shown<'_, Model>,
) {
    let (sun, _, _) = lighting_for(&place, frame.seconds());
    let night_fire = deep_night_scale(sun, 0.07);
    let hearth_boost = hearth_day_boost(sun, interior.0) * night_fire;
    for (entity, fire) in &fires {
        let heat = fire.heat.f32();
        if heat <= 0.02 {
            models.of(entity).hide();
        } else {
            models.of(entity).scale(0.45 + 0.55 * heat);
        }
    }
    for (entity, fire_light) in &fire_lights {
        let heat = fire_light.heat.f32();
        let boost = if fire_light.index == 0 {
            hearth_boost
        } else {
            night_fire
        };
        lights.of(entity).strength(heat * boost);
        if heat > 0.02 {
            lights.of(entity).flicker(0.24 * heat);
        }
    }
    for (entity, wisp) in &wisps {
        let active = wisp.active.f32();
        if active <= 0.02 {
            models.of(entity).hide();
        } else {
            models.of(entity).scale(0.35 + 0.55 * active);
        }
    }
}

/// Switch streetlamps and the porch lantern smoothly by daylight/storm state alongside their bulbs.
#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn glow_lamps(
    place: Res<'_, Battery>,
    interior: Res<'_, InteriorBounce>,
    frame: Frame<'_>,
    lamps: Query<'_, (Entity, &Lamp)>,
    bulbs: Query<'_, Entity, With<LampBulb>>,
    mut lights: Shown<'_, Light3d>,
    mut models: Shown<'_, Model>,
) {
    let elapsed = frame.seconds();
    let (sun, _, _) = lighting_for(&place, elapsed);
    let lamp_on = lamp_on_for(&place, elapsed);
    let night_street = deep_night_scale(sun, 0.014);
    let night_porch = deep_night_scale(sun, 0.05);
    let porch_boost = porch_day_boost(sun, interior.0);
    for (entity, lamp) in &lamps {
        let (boost, night) = if lamp.is_porch {
            (porch_boost, night_porch)
        } else {
            (1.0, night_street)
        };
        lights.of(entity).strength(lamp_on * boost * night);
        if lamp_on > 0.0 {
            lights.of(entity).flicker(0.025 * lamp_on);
        }
    }
    let bulb_scale = 0.40 + 0.60 * night_street;
    let bulb_mat = if lamp_on <= 0.001 {
        Material::matte(Color::hex(0xd8_d2c6)).roughness(0.35)
    } else {
        Material::glowing(Color::hex(0xff_c878)).glow(1.25 * lamp_on * bulb_scale)
    };
    for bulb in &bulbs {
        models.of(bulb).material(bulb_mat);
    }
}

/// Toggle the windowed cabin's warm tungsten table lamp: off by day so pure natural window
/// daylight & snow bounce read cleanly, and glowing warmly during Mode 11's nocturnal storm.
#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn glow_cabin_lamp(
    place: Res<'_, Battery>,
    cabin_lamps: Query<'_, Entity, With<CabinLamp>>,
    cabin_bulbs: Query<'_, Entity, With<CabinLampBulb>>,
    mut lights: Shown<'_, Light3d>,
    mut models: Shown<'_, Model>,
) {
    // Keep effective flux (~4 lm) below the dark-sky eye-adaptation cliff so exposure stays
    // anchored at night darkness, giving a soft amber sideboard glow without drowning out lightning.
    let cabin_on = if place.mode == 11 { 0.010 } else { 0.0 };
    for entity in &cabin_lamps {
        lights.of(entity).strength(cabin_on);
        if cabin_on > 0.0 {
            lights.of(entity).flicker(0.015);
        }
    }
    let cabin_bulb_mat = if cabin_on <= 0.001 {
        Material::matte(Color::hex(0xdf_d6c4)).roughness(0.7)
    } else {
        Material::glowing(Color::hex(0xff_c276)).glow(0.55)
    };
    for bulb in &cabin_bulbs {
        models.of(bulb).material(cabin_bulb_mat);
    }
}
