//! All airborne and surface weather of a 3D game, as each picture shows it:
//! rain streaks, splashes, eave drips, snow, wind-blown spindrift, saltating sand/dust,
//! tumbling leaves, volumetric ground fog with sun shafts, and branching lightning bolts.

use std::{
    cell::Cell,
    sync::{Arc, Mutex, PoisonError},
};

use bytemuck::{Pod, Zeroable};
use thrum_render::{
    contribution::ScenePlace,
    extract::SourceTick,
    runtime::FrameError,
    synthetic::{Rain, SyntheticView},
};

use super::super::lands;
use crate::{TestGame, Weather, WeatherDetail, frame::light3d::LightLook3d, vec3};

mod gpu;
#[cfg(test)]
mod tests;

/// How fast a raindrop falls, in metres a second.
const FALLS: f64 = 8.5;
/// The share of the wind that a raindrop carries by the time it lands.
const CARRIED: f64 = 0.4;
/// How fast a snowflake falls, in metres a second.
const SNOW_FALLS: f64 = 1.65;
/// The share of the wind that a snowflake carries (light flakes drift strongly).
const SNOW_CARRIED: f64 = 0.82;
/// The sides of the boxes of drops that move with the eye, in metres.
const BOXES: [f64; 3] = [10.0, 26.0, 72.0];
/// The sides of the boxes of snowflakes that move with the eye, in metres.
const SNOW_BOXES: [f64; 3] = [11.0, 28.0, 76.0];
const LAMPS: usize = 8;
/// The precipitation that draws every drop/flake there is, in millimetres an hour.
const HARDEST: f32 = 40.0;
const HARDEST_SNOW: f32 = 36.0;
/// Maximum horizontal shelter-projection lean for gale rain (elevation >= 61 deg).
const RAIN_MAX_LEAN: f32 = 0.55;
/// Maximum horizontal shelter-projection lean for snow (elevation >= 74 deg) so roofs shelter
/// windward eaves while distant valley hillsides never shadow the open floor.
const SNOW_MAX_LEAN: f32 = 0.28;
/// Maximum horizontal shelter-projection lean for dust storms (elevation >= 76 deg).
const DUST_MAX_LEAN: f32 = 0.25;
/// Minimum lightning intensity that activates both the surface flash and airborne bolt pass.
pub(super) const BOLT_MIN_INTENSITY: f32 = 0.01;
/// Seconds after which animated weather clocks wrap.
const CLOCK: f64 = 512.0;

/// A lamp as `rain/particles.wgsl` reads it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Lamp {
    at_reach: [f32; 4],
    light_outer: [f32; 4],
    toward_inner: [f32; 4],
}

/// One picture's airborne weather uniform. `rain/particles.wgsl` declares the exact same layout.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Falling {
    /// Rain velocity xyz (m/s) and rain intensity 0..1 (w).
    goes: [f32; 4],
    /// Snow velocity xyz (m/s) and snowfall intensity 0..1 (w).
    snow_goes: [f32; 4],
    /// Rain wrapping boxes `[offset_x, offset_y, offset_z, side]`.
    boxes: [[f32; 4]; 3],
    /// Snow wrapping boxes `[offset_x, offset_y, offset_z, side]`.
    snow_boxes: [[f32; 4]; 3],
    /// Rain laps 0..2 and active lamp count (w).
    laps: [u32; 4],
    /// Snow laps 0..2 and weather detail tier 0..3 (w).
    snow_laps: [u32; 4],
    /// Wind travel xz, clock seconds, and inverse render height.
    air: [f32; 4],
    /// Ground fog density (x), dust intensity (y), snow cover (z), wind/leaf drive (w).
    medium: [f32; 4],
    /// Mean wind xz (xy), fog base altitude y (z), fog scale height m (w).
    wind_meta: [f32; 4],
    /// Lightning strike world position xyz and flash intensity (w).
    bolt: [f32; 4],
    /// Lightning seed (x), is_ground 0/1 (y), fog march steps (z), quality particle percent (w).
    bolt_meta: [u32; 4],
    lamps: [Lamp; LAMPS],
}

type Shared = Arc<Mutex<Option<Falling>>>;

/// Brings each picture's weather to the scene surface state and to the airborne FX drawer.
pub(super) struct Rains {
    place: ScenePlace,
    shared: Shared,
    /// Whether the airborne weather drawer was attached.
    drawn: Cell<bool>,
    /// Which way the last precipitation came from, so sheltered dry/bare lines stay steady.
    came: Cell<[f32; 3]>,
}

/// Make a place for airborne weather, and attach what draws it if the scene's weather uses it.
pub(super) fn prepare(game: &TestGame) -> (Rains, ScenePlace) {
    let rains = Rains {
        place: ScenePlace::default(),
        shared: Shared::default(),
        drawn: Cell::new(false),
        came: Cell::new([0.0, 1.0, 0.0]),
    };
    let weather = game.authority.state.resources.get::<Weather>();
    rains.follow(weather);
    if let Some(weather) = weather {
        let has_land = game.authority.state.level3d.land().is_some();
        let wind = weather.wind_now();
        let wind_speed = wind.x.float().hypot(wind.z.float());
        if has_land && wind_speed > 6.0 {
            rains.attach();
        }
    }
    let place = rains.place.clone();
    (rains, place)
}

/// Compute a bounded horizontal shelter-projection lean from wind so roofs shelter realistically
/// under windward eaves without valley ridges shadowing the open yard.
fn shelter_lean(wind: [f32; 2], factor: f64, max_lean: f32) -> [f32; 3] {
    #[expect(clippy::cast_possible_truncation, reason = "a bounded slope")]
    let raw = glam::Vec2::new(
        -(f64::from(wind[0]) * factor) as f32,
        -(f64::from(wind[1]) * factor) as f32,
    );
    if !raw.is_finite() {
        return [0.0, 1.0, 0.0];
    }
    let lean = raw.clamp_length_max(max_lean);
    [lean.x, 1.0, lean.y]
}

/// Nonlinear rainfall share so light rain still reads clearly.
fn share(rain: f32) -> f32 {
    (rain / HARDEST).clamp(0.0, 1.0).powf(0.6)
}

/// Nonlinear snowfall share so light snow still reads clearly.
fn snow_share(snow: f32) -> f32 {
    (snow / HARDEST_SNOW).clamp(0.0, 1.0).powf(0.62)
}

/// Cubic Hermite smoothstep on `[edge0, edge1]`.
fn smoothstep(edge0: f32, edge1: f32, x: f32) -> f32 {
    let t = ((x - edge0) / (edge1 - edge0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Quality tier scaling for particle density (%) and half-resolution volumetric fog raymarch steps.
const fn tier_budget(detail: WeatherDetail) -> (u32, u32) {
    match detail {
        WeatherDetail::Low => (44, 12),
        WeatherDetail::Medium => (55, 14),
        WeatherDetail::High => (82, 16),
        WeatherDetail::Ultra => (100, 20),
    }
}

/// The place on the ground under an eye, which no rule made, so it may be anywhere.
fn ground(eye: [f32; 3]) -> crate::Vec3 {
    let [x, _, z] = eye.map(|axis| if axis.is_finite() { axis } else { 0.0 });
    vec3(crate::num(x), 0, crate::num(z))
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "less than a box, or a clock that starts again"
)]
fn within(value: f64, round: f64) -> f32 {
    value.rem_euclid(round) as f32
}

struct WeatherSnapshot {
    wet: f32,
    rain: f32,
    snow: f32,
    snow_cover: f32,
    ice_cover: f32,
    fog: f32,
    dust: f32,
    temperature: f32,
    melt: f32,
    bolt: [f32; 4],
    bolt_seed: u32,
    bolt_ground: u32,
}

impl Rains {
    fn attach(&self) {
        if !self.drawn.get() {
            self.drawn.set(true);
            let drawer = gpu::Drawer::new(Arc::clone(&self.shared));
            self.place.put(Some(Box::new(drawer)));
        }
    }

    fn follow(&self, weather: Option<&Weather>) {
        if weather.is_some_and(Weather::may_rain) {
            self.attach();
        }
    }

    /// Apply the tick's weather to the scene view (surfaces/water) and the airborne FX pass.
    pub(super) fn over(
        &self,
        game: &TestGame,
        (source, alpha): (SourceTick, f32),
        view: &SyntheticView,
    ) -> Result<SyntheticView, FrameError> {
        let weather = game.authority.state.resources.get::<Weather>();
        self.follow(weather);
        let eye = view.camera_position();
        let snap = snapshot(weather, eye);
        let air = lands::air(game, source, alpha);
        let falling = share(snap.rain);
        let snow_falling = snow_share(snap.snow);
        let wind_speed = air.wind[0].hypot(air.wind[1]);

        if snap.rain > 0.0 && snap.rain >= snap.snow {
            self.came
                .set(shelter_lean(air.wind, CARRIED / FALLS, RAIN_MAX_LEAN));
        } else if snap.snow > 0.0 {
            self.came.set(shelter_lean(
                air.wind,
                SNOW_CARRIED * 0.06 / SNOW_FALLS,
                SNOW_MAX_LEAN,
            ));
        } else if snap.dust > 0.05 {
            self.came.set(shelter_lean(air.wind, 0.02, DUST_MAX_LEAN));
        }

        let detail = game.look.weather;
        // Blowing leaves belong to landscapes with terrain/foliage, not bare flat rooms or void skies.
        let has_land = game.authority.state.level3d.land().is_some();
        let leaf_drive = if has_land {
            let dry_wind = ((wind_speed - 6.0) / 14.0).clamp(0.0, 1.0);
            // Heavy rain weighs wet leaves down; only gales above 10 m/s lift a gentle scatter.
            let wet_gale = ((wind_speed - 10.0) / 14.0).clamp(0.0, 1.0) * 0.45;
            let rain_damping = falling.clamp(0.0, 1.0);
            let base = dry_wind * (1.0 - rain_damping) + wet_gale * rain_damping;
            let winter_stop = (1.0 - ((snap.snow_cover - 0.12) / 0.20).clamp(0.0, 1.0))
                * (1.0 - (snow_falling * 4.0).clamp(0.0, 1.0))
                * ((snap.temperature - 0.5) / 2.5).clamp(0.0, 1.0);
            base * winter_stop
        } else {
            0.0
        };
        let spindrift = (snap.snow_cover > 0.35 || snow_falling > 0.35) && wind_speed > 11.5;
        let any_airborne = falling > 0.0
            || snow_falling > 0.0
            || spindrift
            || snap.fog > 0.005
            || snap.dust > 0.01
            || leaf_drive > 0.02
            || snap.bolt[3] > BOLT_MIN_INTENSITY;
        if any_airborne {
            self.attach();
        }

        let looks = game.screen.looks.borrow();
        let falls = any_airborne.then(|| {
            falling_at(
                eye,
                falling,
                snow_falling,
                &snap,
                leaf_drive,
                detail,
                &air,
                &looks.lamps.lights,
            )
        });
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = falls;

        let shelter_active = any_airborne
            || snap.snow_cover > 0.01
            || snap.wet > 0.01
            || snap.dust > 0.01
            || snap.ice_cover > 0.01;
        let shown = Rain {
            from: self.came.get(),
            // Under a thunderhead's own shaft the ground is wet even if broad weather is dry.
            wet: snap.wet.max(falling),
            falling,
            seconds: within(air.seconds, CLOCK),
            temperature: snap.temperature,
            snow: snap.snow_cover,
            ice: snap.ice_cover,
            melt: snap.melt,
            dust: snap.dust,
            detail: f32::from(detail.tier()),
            wind: air.wind,
            travel: [within(air.travel[0], 4096.0), within(air.travel[1], 4096.0)],
            flash: snap.bolt,
            shelter_active,
        };
        view.with_rain(Some(shown)).map_err(FrameError::Render)
    }
}

fn snapshot(weather: Option<&Weather>, eye: [f32; 3]) -> WeatherSnapshot {
    let Some(weather) = weather else {
        return WeatherSnapshot {
            wet: 0.0,
            rain: 0.0,
            snow: 0.0,
            snow_cover: 0.0,
            ice_cover: 0.0,
            fog: 0.0,
            dust: 0.0,
            temperature: 15.0,
            melt: 0.0,
            bolt: [0.0; 4],
            bolt_seed: 0,
            bolt_ground: 0,
        };
    };
    let rain = weather.rain_at(ground(eye)).float();
    let snow = weather.snow_now().float();
    let snow_cover = weather.snow_cover_now().float();
    let ice_cover = weather.ice_now().float();
    let temperature = weather.temperature_now().float();
    let frozen = snow_cover.max(ice_cover);
    let melt = if temperature > 0.0 && frozen > 0.0 {
        let frozen_fade = smoothstep(0.0, 0.14, frozen);
        (temperature / 12.0 + rain / 30.0).clamp(0.0, 1.0) * frozen_fade
    } else {
        0.0
    };
    let (bolt, bolt_seed, bolt_ground) =
        weather.lightning_now().map_or(([0.0; 4], 0, 0), |strike| {
            let intensity = strike.intensity.float();
            if intensity <= BOLT_MIN_INTENSITY {
                return ([0.0; 4], 0, 0);
            }
            let pos = strike.position.f32();
            let y = if strike.is_ground { 90.0 } else { 260.0 };
            (
                [pos[0], y, pos[2], intensity],
                strike.seed.max(1),
                u32::from(strike.is_ground),
            )
        });
    WeatherSnapshot {
        wet: weather.wetness_now().float(),
        rain,
        snow,
        snow_cover,
        ice_cover,
        fog: weather.fog_now().float(),
        dust: weather.dust_now().float(),
        temperature,
        melt,
        bolt,
        bolt_seed,
        bolt_ground,
    }
}

/// Build the airborne weather uniform for one picture.
#[expect(clippy::too_many_arguments, reason = "packs one flat GPU uniform")]
fn falling_at(
    eye: [f32; 3],
    falling: f32,
    snow_falling: f32,
    snap: &WeatherSnapshot,
    leaf_drive: f32,
    detail: WeatherDetail,
    air: &thrum_land_gpu::Air,
    lights: &[LightLook3d],
) -> Falling {
    let eye64 = eye.map(f64::from);
    let gone = [
        air.travel[0] * CARRIED,
        -FALLS * air.seconds,
        air.travel[1] * CARRIED,
    ];
    let snow_gone = [
        air.travel[0] * SNOW_CARRIED,
        -SNOW_FALLS * air.seconds,
        air.travel[1] * SNOW_CARRIED,
    ];
    let mut lamps = [Lamp::default(); LAMPS];
    let count = nearest(eye64, lights, &mut lamps);

    #[expect(clippy::cast_possible_truncation, reason = "drop speed fits f32")]
    let [east, down, south] = [
        f64::from(air.wind[0]) * CARRIED,
        -FALLS,
        f64::from(air.wind[1]) * CARRIED,
    ]
    .map(|axis| axis as f32);

    #[expect(clippy::cast_possible_truncation, reason = "flake speed fits f32")]
    let [s_east, s_down, s_south] = [
        f64::from(air.wind[0]) * SNOW_CARRIED,
        -SNOW_FALLS,
        f64::from(air.wind[1]) * SNOW_CARRIED,
    ]
    .map(|axis| axis as f32);

    let make_laps = |origin: [f64; 3], sides: [f64; 3]| -> [u32; 3] {
        sides.map(|side| {
            #[expect(
                clippy::cast_possible_truncation,
                clippy::cast_sign_loss,
                reason = "it only tells one lap from the next"
            )]
            let lap = ((origin[1] - eye64[1]) / side).floor().rem_euclid(1e6) as u32;
            lap
        })
    };
    let make_boxes = |origin: [f64; 3], sides: [f64; 3]| -> [[f32; 4]; 3] {
        sides.map(|side| {
            let [x, y, z] = std::array::from_fn(|axis| within(origin[axis] - eye64[axis], side));
            #[expect(clippy::cast_possible_truncation, reason = "a few metres")]
            let side = side as f32;
            [x, y, z, side]
        })
    };
    let r_laps = make_laps(gone, BOXES);
    let s_laps = make_laps(snow_gone, SNOW_BOXES);
    let (tier_pct, fog_steps) = tier_budget(detail);
    // Mist hugs valleys & water (lower scale height); thick fog rises higher through trees.
    let fog_height = 12.0 + 22.0 * snap.fog;
    let fog_base = -2.0_f32;

    Falling {
        goes: [east, down, south, falling],
        snow_goes: [s_east, s_down, s_south, snow_falling],
        boxes: make_boxes(gone, BOXES),
        snow_boxes: make_boxes(snow_gone, SNOW_BOXES),
        laps: [r_laps[0], r_laps[1], r_laps[2], count],
        snow_laps: [s_laps[0], s_laps[1], s_laps[2], u32::from(detail.tier())],
        air: [
            within(air.travel[0], 9.0 * 4096.0),
            within(air.travel[1], 9.0 * 4096.0),
            within(air.seconds, CLOCK),
            0.0,
        ],
        medium: [snap.fog, snap.dust, snap.snow_cover, leaf_drive],
        wind_meta: [air.wind[0], air.wind[1], fog_base, fog_height],
        bolt: snap.bolt,
        bolt_meta: [snap.bolt_seed, snap.bolt_ground, fog_steps, tier_pct],
        lamps,
    }
}

/// The RGB candela of a lamp bright and wide enough to light airborne weather.
fn active_lamp_rgb(lamp: &LightLook3d) -> Option<[f32; 3]> {
    if !(lamp.lumens > 0.01
        && lamp.lumens.is_finite()
        && lamp.reach > 0.25
        && lamp.reach.is_finite()
        && lamp.at.iter().all(|axis| axis.is_finite()))
    {
        return None;
    }
    let candela = lamp.candela();
    if !(candela > 0.01 && candela.is_finite()) {
        return None;
    }
    let [r, g, b, _] = lamp
        .color
        .0
        .map(|channel| channel.float().max(0.0) * candela);
    let luminance = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    (luminance > 0.01 && luminance.is_finite()).then_some([r, g, b])
}

/// The active lamps that light the most of what falls round an eye, sorted nearest-first.
fn nearest(eye: [f64; 3], lights: &[LightLook3d], into: &mut [Lamp; LAMPS]) -> u32 {
    let far = |lamp: &LightLook3d| -> f64 {
        let square = |axis: usize| (f64::from(lamp.at[axis]) - eye[axis]).powi(2);
        (square(0) + square(1) + square(2)).sqrt() - f64::from(lamp.reach)
    };
    let mut lit: Vec<_> = lights
        .iter()
        .filter_map(|lamp| Some((far(lamp), lamp, active_lamp_rgb(lamp)?)))
        .collect();
    lit.sort_by(|(one, _, _), (other, _, _)| one.total_cmp(other));
    lit.truncate(LAMPS);
    for (&(_, lamp, [r, g, b]), into) in lit.iter().zip(into) {
        let [x, y, z] = lamp.at;
        // One that shines all round is whole at every angle.
        let [inner, outer] = lamp.cone().map_or([-2.0, -3.0], |cone| cone.map(f32::cos));
        let toward = glam::Vec3::from(lamp.toward.unwrap_or_default());
        let [i, j, k] = toward.normalize_or(glam::Vec3::NEG_Y).to_array();
        *into = Lamp {
            at_reach: [x, y, z, lamp.reach],
            light_outer: [r, g, b, outer],
            toward_inner: [i, j, k, inner],
        };
    }
    u32::try_from(lit.len()).unwrap_or(0)
}
