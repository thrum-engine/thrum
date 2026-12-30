//! Both particle spaces sample the same values and advance one birth record.
//! This code owns no screen, queues or submission state.
use crate::{
    EffectAsset,
    data::schema_id,
    ids::{
        hash::{mix64, unit_f32},
        location::Made,
    },
};
use thrum_schema::effect::{EffectSprite, Range};

/// Which sprite frame or clip a settled particle draws, if not the SDK's soft dot.
#[cfg_attr(
    not(thrum_play),
    expect(dead_code, reason = "only the play host reads particle art")
)]
#[derive(Clone, Copy, Debug)]
pub(crate) enum ParticleArt {
    SoftDot,
    Frame(u128),
    Clip(u128),
}

#[derive(Clone, Copy)]
pub(super) struct LiveParticle {
    pub(super) effect: EffectAsset,
    pub(super) stream_id: u64,
    pub(super) birth_time: f64,
    pub(super) life: f64,
    pub(super) origin: [f32; 3],
    pub(super) offset: [f32; 3],
    pub(super) velocity: [f32; 3],
    pub(super) spin: f32,
    pub(super) scale: f32,
    pub(super) color_mul: [f32; 4],
    pub(super) unlit_override: bool,
    pub(super) seed: u64,
    /// What a 3D particle has besides.
    pub(super) deep: Deep,
    pub(super) made: Made,
}

impl LiveParticle {
    /// The last moment this particle is alive.
    pub(super) fn dies(&self) -> f64 {
        self.birth_time + self.life + CLOCK_ROUNDING
    }
}

/// Seconds that one moment may differ by between two picture rates, from adding up their steps.
pub(super) const CLOCK_ROUNDING: f64 = 1e-5;

pub(super) fn sample_range(range: Range, seed: u64, channel: u64) -> f32 {
    if (range.max - range.min).abs() <= f32::EPSILON {
        range.min
    } else {
        range.min + (range.max - range.min) * unit_f32(seed, channel)
    }
}

/// A multiplier as a frame function gave it, or one for what is no size or count.
pub(super) fn factor(value: f32) -> f32 {
    if value.is_finite() && value >= 0.0 {
        value
    } else {
        1.0
    }
}

/// How many particles a burst of `count` throws.
pub(super) fn thrown(count: u32, rate: f32, amount: f32) -> usize {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "nonnegative scaled particle count"
    )]
    let count = (f64::from(count) * f64::from(factor(rate)) * f64::from(amount)).round() as usize;
    count
}

/// The seed of a burst and of its particle at `index`.
pub(super) fn burst_seed(effect: EffectAsset, burst: u64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "folding 128-bit asset ID into a 64-bit seed"
    )]
    let effect = (effect.id as u64) ^ ((effect.id >> 64) as u64).rotate_left(17);
    mix64(effect ^ burst.wrapping_mul(0x9e37_79b9_7f4a_7c15))
}

pub(super) fn nth_seed(base: u64, index: u64) -> u64 {
    mix64(base ^ index.wrapping_mul(0x517c_c1b7_2722_0a95))
}

/// How far a particle has flown at `age`: what its first speed is multiplied by, and what a steady
/// push is. The exact answer under drag, so the picture rate does not change it.
pub(super) fn flown(age: f64, drag: f32) -> (f64, f64) {
    let drag = f64::from(drag.max(0.0));
    if drag == 0.0 {
        return (age, 0.5 * age * age);
    }
    let x = drag * age;
    if x < 1e-4 {
        let a = age * (1.0 - x * (0.5 - x * (1.0 / 6.0 - x / 24.0)));
        let b = age * age * (0.5 - x * (1.0 / 6.0 - x * (1.0 / 24.0 - x / 120.0)));
        (a, b)
    } else {
        let em = (-x).exp();
        let a = (1.0 - em) / drag;
        let b = (age - a) / drag;
        (a, b)
    }
}

/// The frame, clip or soft dot that a particle of this seed draws.
pub(super) fn art(sprite: Option<&EffectSprite>, seed: u64) -> ParticleArt {
    match sprite {
        None => ParticleArt::SoftDot,
        Some(EffectSprite::Frame(name)) => ParticleArt::Frame(schema_id(name, &[])),
        Some(EffectSprite::Frames(names)) if names.is_empty() => ParticleArt::SoftDot,
        Some(EffectSprite::Frames(names)) => {
            #[expect(
                clippy::cast_possible_truncation,
                reason = "index modulo small frame list"
            )]
            let idx = (seed as usize) % names.len();
            ParticleArt::Frame(schema_id(&names[idx], &[]))
        }
        Some(EffectSprite::Clip(name)) => ParticleArt::Clip(schema_id(name, &[])),
    }
}

/// What a live particle has only in 3D.
#[derive(Clone, Copy)]
pub(super) struct Deep {
    pub(super) group: u32,
    /// The way it was thrown, of length one.
    pub(super) way: [f32; 3],
    /// What the wind has done to it.
    pub(super) wind: Blown,
    /// Where the last picture had it.
    pub(super) before: Option<[f32; 3]>,
}

impl Deep {
    pub(super) const NONE: Self = Self {
        group: 0,
        way: [0.0; 3],
        wind: Blown::NONE,
        before: None,
    };
}

/// What the wind has done to one particle. Under one wind that has an exact answer at every age, so
/// it is worked out anew only when the wind changes, from where the particle is then.
#[derive(Clone, Copy)]
pub(super) struct Blown {
    pub(super) wind: [f32; 3],
    pub(super) since: f64,
    /// How far the winds before this one had carried it, and how fast it went with them.
    pub(super) far: [f64; 3],
    pub(super) fast: [f64; 3],
}

impl Blown {
    const NONE: Self = Self::new([0.0; 3], 0.0);

    pub(super) const fn new(wind: [f32; 3], since: f64) -> Self {
        Self {
            wind,
            since,
            far: [0.0; 3],
            fast: [0.0; 3],
        }
    }

    /// How far the wind has carried it by `now`, and how fast it goes with it. What drag wears off is
    /// its speed against the air.
    pub(super) fn at(&self, now: f64, drag: f32) -> [[f64; 3]; 2] {
        let time = (now - self.since).max(0.0);
        let (a, _) = flown(time, drag);
        let slowed = (-f64::from(drag.max(0.0)) * time).exp();
        let against = |i: usize| self.fast[i] - f64::from(self.wind[i]);
        let wind = |i: usize| f64::from(self.wind[i]);
        [
            std::array::from_fn(|i| self.far[i] + wind(i) * time + against(i) * a),
            std::array::from_fn(|i| wind(i) + against(i) * slowed),
        ]
    }

    /// Take another wind from here on.
    pub(super) fn turn(&mut self, wind: [f32; 3], now: f64, drag: f32) {
        if wind.map(f32::to_bits) != self.wind.map(f32::to_bits) {
            [self.far, self.fast] = self.at(now, drag);
            (self.wind, self.since) = (wind, now);
        }
    }
}
