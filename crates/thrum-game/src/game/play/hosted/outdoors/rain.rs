//! The rain of a 3D game's weather, as each picture shows it.
//!
//! The game's world holds the weather; this only shows it. [`Rains::over`] tells the scene which way the
//! drops come and how wet they have left the ground, and the light step does the rest: what stands in
//! the level keeps the rain off what is under it, wherever that is. [`gpu`] draws the drops themselves.
//! It is made once a game's weather turns to rain, which is a while before the first drop, so a game
//! that starts dry waits for nothing.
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
use crate::{TestGame, Weather, frame::light3d::LightLook3d, vec3};

mod gpu;
#[cfg(test)]
mod tests;

/// How fast a drop falls, in metres a second.
const FALLS: f64 = 8.5;
/// The share of the wind that a drop is carried along with by the time it lands. The air is slower near
/// the ground, and a big drop is slow to follow.
const CARRIED: f64 = 0.4;
/// The sides of the boxes of drops that go along with the eye, in metres: near ones, and further off
/// ones of which each stands for more.
const BOXES: [f64; 3] = [10.0, 26.0, 72.0];
const LAMPS: usize = 8;
/// The rain that draws every drop there is, in millimetres an hour.
const HARDEST: f32 = 40.0;
/// Seconds after which the clock of the rings and splashes starts again.
const CLOCK: f64 = 512.0;

/// A lamp as `drops.wgsl` reads it: where it is and how far it reaches, its light in candela and the
/// cosine at which a cone's light ends, and the way a cone shines and the cosine at which it is whole.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Lamp {
    at_reach: [f32; 4],
    light_outer: [f32; 4],
    toward_inner: [f32; 4],
}

/// One picture's drops. `rain/drops.wgsl` declares the same.
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
#[repr(C)]
struct Falling {
    goes: [f32; 4],
    boxes: [[f32; 4]; 3],
    laps: [u32; 4],
    air: [f32; 4],
    lamps: [Lamp; LAMPS],
}

type Shared = Arc<Mutex<Option<Falling>>>;

/// Brings each picture's rain to the scene and to the part that draws drops.
pub(super) struct Rains {
    place: ScenePlace,
    shared: Shared,
    /// Whether the part that draws was asked for.
    drawn: Cell<bool>,
    /// Which way the last drops came from. Where a roof kept the ground dry it stays dry, whatever the
    /// wind does after the rain.
    came: Cell<[f32; 3]>,
}

/// Make a place for the drops, and what draws them if it may rain soon.
pub(super) fn prepare(game: &TestGame) -> (Rains, ScenePlace) {
    let rains = Rains {
        place: ScenePlace::default(),
        shared: Shared::default(),
        drawn: Cell::new(false),
        came: Cell::new([0.0, 1.0, 0.0]),
    };
    rains.follow(game.authority.state.resources.get::<Weather>());
    let place = rains.place.clone();
    (rains, place)
}

/// How much of the rain there can be falls, from the millimetres of an hour. A light rain is a good
/// part of it, or nobody would see it.
fn share(rain: f32) -> f32 {
    (rain / HARDEST).clamp(0.0, 1.0).powf(0.6)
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

impl Rains {
    fn follow(&self, weather: Option<&Weather>) {
        if weather.is_some_and(Weather::may_rain) && !self.drawn.get() {
            self.drawn.set(true);
            let drawer = gpu::Drawer::new(Arc::clone(&self.shared));
            self.place.put(Some(Box::new(drawer)));
        }
    }

    /// Let the weather rain on a picture that this view sees.
    pub(super) fn over(
        &self,
        game: &TestGame,
        (source, alpha): (SourceTick, f32),
        view: &SyntheticView,
    ) -> Result<SyntheticView, FrameError> {
        let weather = game.authority.state.resources.get::<Weather>();
        self.follow(weather);
        let eye = view.camera_position();
        let rain = weather.map(|weather| {
            let falls = weather.rain_at(ground(eye));
            (weather.wetness_now().float(), falls.float())
        });
        let (wet, rain) = rain.unwrap_or_default();
        let air = lands::air(game, source, alpha);
        let falling = share(rain);
        if rain > 0.0 {
            #[expect(clippy::cast_possible_truncation, reason = "a slope")]
            let lean = air
                .wind
                .map(|axis| -(f64::from(axis) * CARRIED / FALLS) as f32);
            self.came.set([lean[0], 1.0, lean[1]]);
        }
        let looks = game.screen.looks.borrow();
        let falls = (rain > 0.0).then(|| falling_at(eye, falling, &air, &looks.lamps.lights));
        *self.shared.lock().unwrap_or_else(PoisonError::into_inner) = falls;
        let shown = Rain {
            from: self.came.get(),
            // Under a cloud's own shaft the ground is wet though the weather is dry.
            wet: wet.max(falling),
            falling,
            seconds: within(air.seconds, CLOCK),
        };
        view.with_rain(Some(shown)).map_err(FrameError::Render)
    }
}

/// The drops round an eye.
fn falling_at(
    eye: [f32; 3],
    falling: f32,
    air: &thrum_land_gpu::Air,
    lights: &[LightLook3d],
) -> Falling {
    let eye = eye.map(f64::from);
    let gone = [
        air.travel[0] * CARRIED,
        -FALLS * air.seconds,
        air.travel[1] * CARRIED,
    ];
    let mut lamps = [Lamp::default(); LAMPS];
    let count = nearest(eye, lights, &mut lamps);
    #[expect(clippy::cast_possible_truncation, reason = "a drop's speed")]
    let [east, down, south] = [
        f64::from(air.wind[0]) * CARRIED,
        -FALLS,
        f64::from(air.wind[1]) * CARRIED,
    ]
    .map(|axis| axis as f32);
    let laps = BOXES.map(|side| {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "it only tells one lap from the next"
        )]
        let lap = ((gone[1] - eye[1]) / side).floor().rem_euclid(1e6) as u32;
        lap
    });
    Falling {
        goes: [east, down, south, falling],
        boxes: BOXES.map(|side| {
            let [x, y, z] = std::array::from_fn(|axis| within(gone[axis] - eye[axis], side));
            #[expect(clippy::cast_possible_truncation, reason = "a few metres")]
            let side = side as f32;
            [x, y, z, side]
        }),
        laps: [laps[0], laps[1], laps[2], count],
        air: [
            within(air.travel[0], 9.0 * 4096.0),
            within(air.travel[1], 9.0 * 4096.0),
            within(air.seconds, CLOCK),
            0.0,
        ],
        lamps,
    }
}

/// The lamps that light the most of what falls round an eye, and how many there are.
fn nearest(eye: [f64; 3], lights: &[LightLook3d], into: &mut [Lamp; LAMPS]) -> u32 {
    let far = |lamp: &LightLook3d| -> f64 {
        let square = |axis: usize| (f64::from(lamp.at[axis]) - eye[axis]).powi(2);
        (square(0) + square(1) + square(2)).sqrt() - f64::from(lamp.reach)
    };
    let mut lit: Vec<_> = lights
        .iter()
        .filter(|lamp| lamp.lumens > 0.0 && lamp.at.iter().all(|axis| axis.is_finite()))
        .map(|lamp| (far(lamp), lamp))
        .collect();
    lit.sort_by(|(one, _), (other, _)| one.total_cmp(other));
    lit.truncate(LAMPS);
    for ((_, lamp), into) in lit.iter().zip(into) {
        let candela = lamp.candela();
        let [r, g, b, _] = lamp
            .color
            .0
            .map(|channel| channel.float().max(0.0) * candela);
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
