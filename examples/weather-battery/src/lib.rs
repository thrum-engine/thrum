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
//!
//! Views (`Battery::view`):
//! - `0`: Holistic valley view (with subtle orbital drift when `animate` is true)
//! - `1`: Close-up POI A tailored to the active mode
//! - `2`: Close-up POI B tailored to the active mode

pub mod rules;

use rules::{Battery, Fire, Lamp, WindSock};
use thrum::{WeatherDetail, prelude::*};

/// Describe the weather battery with `WeatherDetail::High`.
pub fn game() -> Game {
    game_with_detail(WeatherDetail::High)
}

/// Describe the weather battery with an explicit [`WeatherDetail`] tier.
pub fn game_with_detail(detail: WeatherDetail) -> Game {
    Game::new("Weather Battery")
        .add(rules_module!(crate::rules))
        .look(Look::standard().weather(detail))
        .scene(valley)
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
    scene.each_frame((sky, watch, glow));
}

/// Scenario lighting defaults: `[sun_elevation_deg, sun_bearing_deg, haze]`.
fn lighting_for(place: &Battery, elapsed: f32) -> (f32, f32, f32) {
    let (default_sun, bearing, haze) = match place.mode {
        0 => (36.0, 220.0, 0.10), // Clear crisp afternoon
        1 => (26.0, 200.0, 0.18), // Overcast diffuse
        2 => (24.0, 245.0, 0.32), // Wind & ochre sandstorm
        3 => match place.phase {
            0 => (12.0, 220.0, 0.28), // Golden low Sun behind western pines for volumetric shafts
            _ => (3.0, 210.0, 0.35),  // Dusk thick fog for glowing lamp cones
        },
        4 => (22.0, 235.0, 0.22), // Heavy rainstorm
        5 => (4.0, 215.0, 0.25),  // Moody twilight thunderstorm so HDR lightning pops
        6 => match place.phase {
            0 => (18.0, 205.0, 0.20), // Steady snowfall
            1 => (14.0, 225.0, 0.30), // Fierce blizzard spindrift
            _ => (30.0, 210.0, 0.10), // Bright crisp winter Sun for snow sparkle & subsurface wrap
        },
        7 => match place.phase {
            0 => (22.0, 205.0, 0.14), // Partial freeze (shore frozen, deep & rapids open)
            1 => (25.0, 200.0, 0.12), // Deep freeze (thick parallax ice + light snow)
            _ => (32.0, 225.0, 0.16), // Warm spring thaw (glossy meltwater pools)
        },
        // Mode 8: Transitions — gently shift Sun across the 18s cycle.
        _ => {
            let cycle = (elapsed / 18.0).clamp(0.0, 1.0);
            let sun = if cycle < 0.35 {
                34.0 - 18.0 * (cycle / 0.35)
            } else if cycle < 0.55 {
                16.0 - 11.0 * ((cycle - 0.35) / 0.20)
            } else if cycle < 0.78 {
                5.0 + 17.0 * ((cycle - 0.55) / 0.23)
            } else {
                22.0 + 12.0 * ((cycle - 0.78) / 0.22)
            };
            (sun, 210.0, 0.18)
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
fn sky(place: Res<'_, Battery>, frame: Frame, mut sky: Screen<'_, Sky>) {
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
        (5, 0) => (
            // Thunderstorm holistic: lower dramatic angle showing sky, valley, wet yard, and bolts over lake.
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
        (_, 0) => ([7.5 + sway * 2.2, 3.8, -14.0], [-1.2, 0.8, 10.0], 58.0),

        // --- Mode 0 (Clear) POIs ---
        (0, 1) => ([4.2, 1.50, 0.8], [-3.8, 0.85, -4.8], 54.0), // Dry grass, stone, slate, steel, shed & cloth
        (0, _) => ([-2.5, 1.7, 9.5], [6.0, -0.2, 22.0], 56.0),  // Pier, shoreline sand & clear lake

        // --- Mode 1 (Overcast) POIs ---
        (1, 1) => ([2.2, 1.6, -2.0], [-5.2, 1.3, -5.2], 56.0), // Diffuse overcast lighting on shed & yard
        (1, _) => ([4.5, 2.2, 5.5], [8.0, 5.5, 28.0], 62.0),   // Cloud deck & muted lake reflection

        // --- Mode 2 (Wind/Sand) POIs ---
        (2, 1) => ([-1.5, 1.15, 8.5], [12.0, 0.5, 22.0], 58.0), // Blowing sand/leaves across shore & choppy waves
        (2, _) => ([2.6, 1.35, -0.5], [-5.8, 1.1, -5.2], 54.0), // Shed leeward shelter, windsock & dusty yard

        // --- Mode 3 (Fog/Mist) POIs ---
        (3, 1) => ([1.5, 1.70, -8.5], [-12.0, 3.2, 8.5], 60.0), // Looking through western pines into low Sun shafts
        (3, _) => ([6.2, 1.55, 0.2], [-1.5, 2.55, -6.0], 58.0), // Full streetlamp & porch lantern fog cones + shed wall check

        // --- Mode 4 (Rain) POIs ---
        (4, 1) => ([1.4, 1.25, -2.4], [-6.8, 0.95, -5.2], 54.0), // Shed open doorway, eave drips, dry vs wet floor
        (4, _) => ([1.6, 1.55, -2.6], [-2.4, 0.35, 4.8], 56.0), // Flat yard/slate puddles AND 16-deg sloped runoff rivulets

        // --- Mode 5 (Thunderstorm) POIs ---
        (5, 1) => ([2.8, 1.20, -6.5], [4.0, 9.5, 32.0], 66.0), // Wet reflective yard/puddles & tall forked bolt + clouds
        (5, _) => ([1.2, 1.25, -2.2], [-6.8, 0.95, -5.2], 54.0), // Shed shelter & lamp in storm flash

        // --- Mode 6 (Snow) POIs ---
        (6, 1) => ([1.5, 1.45, -2.2], [-6.8, 1.1, -5.2], 55.0), // Snow on roof/yard vs bare dry shed interior
        (6, _) => ([4.0, 1.55, 1.0], [-11.0, 1.8, 10.5], 58.0), // Wind-aligned drifts, spindrift, sparkle & cliff shedding

        // --- Mode 7 (Freeze/Melt) POIs ---
        (7, 1) => ([1.4, 2.75, 15.8], [6.8, -0.45, 21.8], 56.0), // Steep pier look-down: low-Fresnel parallax ice & open river mouth
        (7, _) => ([3.2, 1.35, -0.6], [-2.2, 0.65, -4.4], 52.0), // Flat yard/slate puddles freezing / thawing + hoarfrost

        // --- Mode 8 (Transitions) POIs ---
        (_, 1) => ([1.4, 1.35, -2.2], [-6.2, 0.95, -5.2], 56.0),
        (_, _) => ([-2.0, 2.5, 9.5], [7.5, -0.2, 24.0], 58.0),
    }
}

#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn watch(place: Res<'_, Battery>, frame: Frame, mut camera: Screen<'_, Camera3d>) {
    let (eye, to, fov) = camera_for(&place, frame.seconds());
    *camera = Camera3d::looking_at(eye, to).fov(fov);
}

/// Flicker campfires and lamps, and sway the windsock visual indicator.
#[expect(
    clippy::needless_pass_by_value,
    reason = "frame parameters are lent by value"
)]
fn glow(
    fires: Query<'_, (Entity, &Fire)>,
    lamps: Query<'_, Entity, With<Lamp>>,
    socks: Query<'_, (Entity, &WindSock)>,
    mut lights: Shown<'_, Light3d>,
    mut models: Shown<'_, Model>,
) {
    for (entity, fire) in &fires {
        let heat = fire.heat.f32();
        lights.of(entity).strength(heat);
        lights.of(entity).flicker(0.24 * heat);
        if heat <= 0.02 {
            models.of(entity).hide();
        } else {
            models.of(entity).scale(0.45 + 0.55 * heat);
        }
    }
    for lamp in &lamps {
        lights.of(lamp).flicker(0.025);
    }
    for (entity, sock) in &socks {
        let stretch = 0.85 + 0.35 * sock.strain.f32();
        models.of(entity).scale(stretch);
    }
}
