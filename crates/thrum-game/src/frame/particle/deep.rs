//! The particles of a 3D picture: how one is born from an `Effect3d` file, and where it is.
//!
//! They live in `ScreenParticles` as the 2D ones do, by the same closed form. What one burst or
//! stream shares, such as its spot, is a [`Group`].

use std::{
    collections::BTreeMap,
    f32::consts::{PI, TAU},
    sync::OnceLock,
};

use glam::{Quat, Vec3 as Point};

use super::life::{
    Blown, CLOCK_ROUNDING, Deep, LiveParticle, ParticleArt, art, factor, flown, sample_range,
};
use crate::{
    Color, EffectAsset,
    definition::picture::opacity,
    frame::{
        draw3d::roof::Sky,
        sight::{Shapes, Sight},
        spot::{Spot3d, Spotted},
    },
    ids::{hash::unit_f32, location::Made},
};
use thrum_schema::effect::{DeepSpec, EffectSpec, EmitFrom3d, Look3d};

/// One live particle of a 3D picture, returned by [`crate::TestScreen::particles3d`].
///
/// ```
/// fn height(particle: &thrum::DrawnParticle3d) -> f32 { particle.at[1] }
/// ```
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct DrawnParticle3d {
    /// The effect it belongs to.
    ///
    /// ```
    /// fn effect(particle: &thrum::DrawnParticle3d) -> thrum::EffectAsset { particle.effect }
    /// ```
    pub effect: EffectAsset,
    /// Where its middle is in the world, or the front end of a streak.
    ///
    /// ```
    /// fn place(particle: &thrum::DrawnParticle3d) -> [f32; 3] { particle.at }
    /// ```
    pub at: [f32; 3],
    /// Where the streak of an effect with `stretch` ends. The same as `at` for the others.
    ///
    /// ```
    /// fn streaks(particle: &thrum::DrawnParticle3d) -> bool { particle.tail != particle.at }
    /// ```
    pub tail: [f32; 3],
    /// How wide it is in metres.
    ///
    /// ```
    /// fn size(particle: &thrum::DrawnParticle3d) -> f32 { particle.size }
    /// ```
    pub size: f32,
    /// How far it has turned, in radians.
    ///
    /// ```
    /// fn turn(particle: &thrum::DrawnParticle3d) -> f32 { particle.turn }
    /// ```
    pub turn: f32,
    /// Its colour and opacity.
    ///
    /// ```
    /// fn faint(particle: &thrum::DrawnParticle3d) -> bool { particle.color[3] < 0.1 }
    /// ```
    pub color: [f32; 4],
    /// How bright it shines by itself, in times the brightness of white paper in the same picture.
    ///
    /// ```
    /// fn shines(particle: &thrum::DrawnParticle3d) -> bool { particle.glow > 0.0 }
    /// ```
    pub glow: f32,
    /// Seconds since it was born.
    ///
    /// ```
    /// fn age(particle: &thrum::DrawnParticle3d) -> f32 { particle.age }
    /// ```
    pub age: f32,
    /// Seconds it lives.
    ///
    /// ```
    /// fn life(particle: &thrum::DrawnParticle3d) -> f32 { particle.life }
    /// ```
    pub life: f32,
}

/// A particle of this picture with what its host draws it by.
#[cfg_attr(
    not(thrum_play),
    expect(dead_code, reason = "only a host draws particles")
)]
#[derive(Clone, Debug)]
pub(crate) struct Settled {
    pub(crate) drawn: DrawnParticle3d,
    pub(crate) art: ParticleArt,
    pub(crate) look: Look3d,
    /// The way it lies across, for a flat one.
    pub(crate) facing: Option<[f32; 3]>,
    /// Where it was in the last picture.
    pub(crate) before: [f32; 3],
    /// It stays on its spot as that moves.
    pub(crate) follows: bool,
    /// It is as long as it flies in a moment.
    pub(crate) streak: bool,
    /// It stays on a thing in the hand, which nothing covers.
    pub(crate) held: bool,
    pub(crate) seed: u32,
    /// Its place in `ScreenParticles::groups`.
    pub(crate) group: u32,
}

/// Where a burst or stream is asked for in this picture, and which way its particles go.
#[derive(Clone, Copy)]
pub(crate) struct Aim {
    /// What the screen calls the entity whose stream it is.
    pub(crate) of: Option<u128>,
    pub(crate) spot: Spot3d,
    pub(crate) place: Spotted,
    pub(crate) toward: Option<[f32; 3]>,
    pub(crate) drift: [f32; 3],
    pub(crate) made: Made,
}

impl Aim {
    /// Ahead of an entity, or up from a plain place, unless told another way.
    pub(crate) fn axis(&self) -> [f32; 3] {
        let given = self.toward.map(Point::from_array);
        given
            .and_then(Point::try_normalize)
            .unwrap_or_else(|| self.place.turn.map_or(Point::Y, |turn| turn * Point::NEG_Z))
            .to_array()
    }
}

/// What the particles of one burst or stream share.
#[derive(Clone, Debug)]
pub(crate) struct Group {
    pub(crate) effect: EffectAsset,
    pub(crate) spot: Spot3d,
    pub(crate) place: Spotted,
    /// It throws once, and is no stream.
    pub(crate) burst: bool,
    #[cfg_attr(
        not(all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        )),
        expect(dead_code, reason = "only a tool beside a drawn game asks")
    )]
    pub(crate) made: Made,
    drift: [f32; 3],
    /// The strongest wind that its particles can have felt.
    strongest: f32,
    /// It has no effect file, so it is one plain mark.
    mark: bool,
    /// How many of its particles live.
    pub(crate) alive: u32,
    /// The box round where its particles were born, and when the first of them was.
    born: [Point; 2],
    since: f64,
    /// The largest a frame function scaled one of them.
    scale: f32,
    /// The middle of its particles in this picture, where the lamps that light them are asked.
    pub(crate) middle: [f32; 3],
    pub(crate) sky: Sky,
}

impl Group {
    fn new(effect: EffectAsset, aim: &Aim, burst: bool) -> Self {
        Self {
            effect,
            spot: aim.spot,
            place: aim.place,
            burst,
            made: aim.made,
            drift: aim.drift,
            strongest: Point::from_array(aim.drift).length(),
            mark: false,
            alive: 0,
            born: [Point::ZERO; 2],
            since: 0.0,
            scale: 1.0,
            middle: aim.place.at,
            sky: Sky::default(),
        }
    }

    /// Stay with what it is on, or where that was when it did not come to be.
    #[cfg(feature = "multiplayer")]
    pub(super) fn renumber(
        &mut self,
        renumbered: &crate::game::multiplayer::prediction::births::Renumbered,
    ) {
        if !self.spot.renumber(renumbered) {
            self.spot = self.place.at.into();
        }
    }

    /// The group of a stream that was asked for in this picture, `known` if it has one.
    pub(super) fn asked(
        groups: &mut Vec<Self>,
        known: Option<u32>,
        effect: EffectAsset,
        aim: &Aim,
    ) -> u32 {
        if let Some(index) = known {
            let group = &mut groups[index as usize];
            (group.spot, group.place, group.drift) = (aim.spot, aim.place, aim.drift);
            let wind = Point::from_array(aim.drift).length();
            group.strongest = if group.alive == 0 {
                wind
            } else {
                group.strongest.max(wind)
            };
            return index;
        }
        groups.push(Self::new(effect, aim, false));
        u32::try_from(groups.len() - 1).expect("a screen shows fewer than 2^32 effects")
    }

    /// Whether the picture can show any of its particles, from the furthest one can have flown.
    fn seen(&self, sight: &Sight, scene: &Scene<'_>, spec: &EffectSpec, deep: &DeepSpec) -> bool {
        let life = f64::from(spec.life.min.max(spec.life.max)) + CLOCK_ROUNDING;
        let age = (scene.now - self.since).clamp(0.0, life);
        let (a, b) = flown(age, spec.drag);
        let long = |[x, y, z]: [f32; 3]| f64::from(Point::new(x, y, z).length());
        let (x, y, z) = deep.gravity;
        let flown = f64::from(spec.speed.min.abs().max(spec.speed.max.abs())) * a
            + long([x, y, z]) * b
            + f64::from(self.strongest) * age;
        let fastest =
            f64::from(spec.speed.max.abs()) + long([x, y, z]) * a + f64::from(self.strongest);
        // From one corner of its picture to the other, for one that turns about a corner.
        let widest = spec.size.iter().map(|key| key.1).fold(0.0, f32::max)
            * self.scale
            * scene.shapes.of_effect(spec.sprite.as_ref());
        #[expect(
            clippy::cast_possible_truncation,
            reason = "metres in a world of f32 places"
        )]
        let reach = (flown + fastest * f64::from(deep.stretch)) as f32 + widest;
        let (middle, wide) = if spec.follows {
            let from = match deep.from {
                EmitFrom3d::Point => 0.0,
                EmitFrom3d::Sphere(radius) | EmitFrom3d::Disc(radius) => radius,
            };
            (self.place.at, from)
        } else {
            let [least, most] = self.born;
            (
                ((least + most) / 2.0).to_array(),
                (most - least).length() / 2.0,
            )
        };
        sight.sees(middle, reach + wide)
    }
}

/// One particle to bring to life.
pub(super) struct Birth {
    pub(super) effect: EffectAsset,
    pub(super) time: f64,
    /// Where the spot was then.
    pub(super) at: [f32; 3],
    pub(super) scale: f32,
    pub(super) color: [f32; 4],
    pub(super) seed: u64,
    pub(super) group: u32,
}

/// Two ways square to `axis` and to each other.
fn across(axis: Point) -> [Point; 2] {
    let (one, two) = axis.any_orthonormal_pair();
    [one, two]
}

/// A way within a cone about `axis`, each as likely as the next, or any way at all.
fn way(axis: Point, cone: Option<f32>, seed: u64) -> Point {
    let least = cone.map_or(-1.0, |degrees| {
        (degrees.to_radians() / 2.0).clamp(0.0, PI).cos()
    });
    let along = 1.0 - unit_f32(seed, 3) * (1.0 - least);
    let round = unit_f32(seed, 4) * TAU;
    let out = (1.0 - along * along).max(0.0).sqrt();
    let [one, two] = across(axis);
    axis * along + (one * round.cos() + two * round.sin()) * out
}

fn start(axis: Point, from: EmitFrom3d, seed: u64) -> Point {
    match from {
        EmitFrom3d::Point => Point::ZERO,
        EmitFrom3d::Sphere(radius) => {
            let up = 1.0 - 2.0 * unit_f32(seed, 10);
            let round = unit_f32(seed, 11) * TAU;
            let out = (1.0 - up * up).max(0.0).sqrt();
            Point::new(out * round.cos(), up, out * round.sin())
                * (radius * unit_f32(seed, 12).cbrt())
        }
        EmitFrom3d::Disc(radius) => {
            let round = unit_f32(seed, 10) * TAU;
            let [one, two] = across(axis);
            (one * round.cos() + two * round.sin()) * (radius * unit_f32(seed, 11).sqrt())
        }
    }
}

impl Birth {
    pub(super) fn spawn(self, spec: &EffectSpec, aim: &Aim) -> LiveParticle {
        let deep = spec.deep.clone().unwrap_or_default();
        let axis = Point::from_array(aim.axis());
        let mut offset = start(axis, deep.from, self.seed);
        let mut way = way(axis, deep.cone, self.seed);
        let origin = Point::from_array(self.at) + offset;
        if spec.follows
            && let Some(turn) = aim.place.turn
        {
            // It turns with the entity from here on, so it is kept as the entity sees it.
            (offset, way) = (turn.conjugate() * offset, turn.conjugate() * way);
        }
        let speed = sample_range(spec.speed, self.seed, 2);
        LiveParticle {
            made: aim.made,
            effect: self.effect,
            stream_id: 0,
            birth_time: self.time,
            life: f64::from(sample_range(spec.life, self.seed, 1).max(1e-4)),
            origin: origin.to_array(),
            offset: offset.to_array(),
            velocity: (way * speed).to_array(),
            spin: sample_range(spec.spin, self.seed, 5),
            scale: factor(self.scale),
            color_mul: self.color,
            unlit_override: false,
            seed: self.seed,
            deep: Deep {
                group: self.group,
                way: way.to_array(),
                wind: Blown::new(aim.drift, self.time),
                before: None,
            },
        }
    }
}

/// A burst asked for in this picture.
#[derive(Clone, Copy)]
pub(crate) struct Burst3d {
    pub(crate) effect: EffectAsset,
    pub(crate) spot: Spot3d,
    pub(crate) toward: Option<[f32; 3]>,
    pub(crate) drift: [f32; 3],
    pub(crate) color: Color,
    pub(crate) scale: f32,
    pub(crate) rate: f32,
    /// Seconds that the mark of an effect with no file shows.
    pub(crate) lasting: f32,
}

/// What a burst of an effect with no file shows: one soft dot that grows and fades.
fn mark() -> &'static EffectSpec {
    static MARK: OnceLock<EffectSpec> = OnceLock::new();
    MARK.get_or_init(|| EffectSpec {
        count: 1,
        size: vec![(0.0, 0.1), (1.0, 0.5)],
        color: vec![(0.0, (1.0, 1.0, 1.0, 0.8)), (1.0, (1.0, 1.0, 1.0, 0.0))],
        deep: Some(DeepSpec::default()),
        ..EffectSpec::default()
    })
}

/// What a 3D picture settles its particles with.
pub(crate) struct Scene<'a> {
    pub(crate) now: f64,
    /// Seconds since the last picture.
    pub(crate) dt: f32,
    pub(crate) most: usize,
    pub(crate) amount: f32,
    pub(crate) effects: &'a BTreeMap<u128, EffectSpec>,
    /// Where the picture has a spot.
    pub(crate) place: &'a dyn Fn(Spot3d) -> Option<Spotted>,
    /// What the picture shows, for a host that draws no more than that.
    pub(crate) sight: Option<Sight>,
    /// How tall the sprites are, for a host that has read their sheets.
    pub(crate) shapes: &'a Shapes,
    /// What hides the sky, for a host that lights what it draws.
    #[cfg(not(thrum_flat))]
    pub(crate) roofs: Option<&'a crate::frame::draw3d::roof::Roofs<'a>>,
}

mod settle;
impl LiveParticle {
    fn settle(
        &mut self,
        scene: &Scene<'_>,
        group: &Group,
        spec: &EffectSpec,
        deep: &DeepSpec,
    ) -> Option<Settled> {
        let age = (scene.now - self.birth_time).max(0.0);
        if age > self.life + CLOCK_ROUNDING {
            return None;
        }
        let (a, b) = flown(age, spec.drag);
        let (own, offset) = (self.velocity, Point::from_array(self.offset));
        let held = group.place.held.filter(|_| spec.follows);
        let turn = group.place.turn.unwrap_or(Quat::IDENTITY);
        let (from, thrown, way) = if spec.follows {
            let at = Point::from_array(held.map_or(group.place.at, |held| held.at));
            let way = turn * Point::from_array(self.deep.way);
            (
                (at + turn * offset).to_array(),
                (turn * Point::from_array(own)).to_array(),
                way,
            )
        } else {
            (self.origin, own, Point::from_array(self.deep.way))
        };
        let gravity = [deep.gravity.0, deep.gravity.1, deep.gravity.2].map(f64::from);
        let slowed = (-f64::from(spec.drag.max(0.0)) * age).exp();
        self.deep.wind.turn(group.drift, scene.now, spec.drag);
        let [carried, blown] = self.deep.wind.at(scene.now, spec.drag);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a place and a speed in f32"
        )]
        let [at, speed]: [[f32; 3]; 2] = [
            std::array::from_fn(|i| {
                (f64::from(from[i]) + f64::from(thrown[i]) * a + gravity[i] * b + carried[i]) as f32
            }),
            std::array::from_fn(|i| {
                (f64::from(thrown[i]) * slowed + gravity[i] * a + blown[i]) as f32
            }),
        ];
        let behind = |seconds: f32| std::array::from_fn(|i| at[i] - speed[i] * seconds);
        let tail = behind(deep.stretch);
        let before = if spec.follows {
            None
        } else {
            Some(behind(scene.dt.max(0.0)))
        };
        #[expect(clippy::cast_possible_truncation, reason = "particle times in f32")]
        let (part, age, life) = (
            (age / self.life).clamp(0.0, 1.0) as f32,
            age as f32,
            self.life as f32,
        );
        let mut size = spec.sample_size(part) * self.scale;
        let [at, tail] =
            [at, tail].map(|point| held.map_or(point, |held| held.shrink.point(point)));
        if let Some(held) = held {
            size *= held.shrink.small();
        }
        let before = before.or(self.deep.before).unwrap_or(at);
        self.deep.before = Some(at);
        let [r, g, b, a] = spec.sample_color(part);
        let [r2, g2, b2, a2] = self.color_mul;
        Some(Settled {
            drawn: DrawnParticle3d {
                effect: self.effect,
                at,
                tail,
                size,
                turn: self.spin * age,
                color: [r * r2, g * g2, b * b2, opacity(a * a2)],
                glow: deep.glow(),
                age,
                life,
            },
            art: art(spec.sprite.as_ref(), self.seed),
            look: deep.look,
            facing: deep.flat.then(|| way.to_array()),
            before,
            follows: spec.follows,
            streak: deep.stretch > 0.0,
            held: held.is_some(),
            #[expect(clippy::cast_possible_truncation, reason = "any 32 bits of a seed")]
            seed: self.seed as u32,
            group: self.deep.group,
        })
    }
}
