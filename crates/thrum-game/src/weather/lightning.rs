//! Deterministic lightning strikes and sheet flashes driven by [`Weather`].
//!
//! Strikes run on the world's air clock so replays, rewinds, saves, and multiplayer peers see the
//! exact same bolts and flashes on the exact same ticks.

use super::{Air, Weather, in_rate};
use crate::{Data, Num, Seconds, Vec3, num, vec3};

/// How long one strike flashes through its return strokes, in seconds.
const STRIKE_SECONDS: f64 = 0.36;

/// An active lightning strike in the scene, read by rules, sound, and the renderer.
///
/// ```
/// use thrum::prelude::*;
/// let mut weather = Weather::thunderstorm();
/// weather.strike_lightning(vec3(20, 0, -45));
/// let strike = weather.lightning_now().expect("a strike is active");
/// assert!(strike.is_ground && strike.intensity > 0);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightningStrike {
    /// Where the strike lands on the ground (or under the cloud for a sheet flash). Height is zero.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(12, 8, -30));
    /// assert_eq!(weather.lightning_now().expect("strike").position, vec3(12, 0, -30));
    /// ```
    pub position: Vec3,
    /// Present flash strength from 0 to 1, pulsing across rapid return strokes.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(0, 0, -40));
    /// assert!(weather.lightning_now().expect("strike").intensity > 0);
    /// ```
    pub intensity: Num,
    /// True for a forked cloud-to-ground bolt, false for an intra-cloud sheet flash.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(0, 0, -40));
    /// assert!(weather.lightning_now().expect("strike").is_ground);
    /// ```
    pub is_ground: bool,
    /// Deterministic shape seed for branching bolt geometry.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(0, 0, -40));
    /// let _seed: u32 = weather.lightning_now().expect("strike").seed;
    /// ```
    pub seed: u32,
    /// Seconds elapsed since this strike began.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(0, 0, -40));
    /// assert_eq!(weather.lightning_now().expect("strike").age, Seconds::ZERO);
    /// ```
    pub age: Seconds,
}

/// What the world's air holds of an active strike.
#[derive(Data, Copy)]
pub(super) struct ActiveStrike {
    at: [i32; 2],
    started: u64,
    length: u16,
    seed: u32,
    is_ground: bool,
}

/// Deterministic integer mix used for strike timing and placement across every target.
fn mix_u64(mut x: u64) -> u64 {
    x ^= x >> 30;
    x = x.wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x ^= x >> 27;
    x = x.wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

impl ActiveStrike {
    pub(super) fn at_rate(mut self, from: u32, to: u32) -> Self {
        self.started = in_rate(self.started, from, to);
        let scaled = in_rate(u64::from(self.length), from, to).clamp(1, u64::from(u16::MAX));
        self.length = u16::try_from(scaled).unwrap_or(u16::MAX);
        self
    }

    pub(super) fn is_gone(&self, air: &Air) -> bool {
        air.age >= self.started.saturating_add(u64::from(self.length))
    }

    pub(super) fn just_struck(mut self, own: &Air, world: &Air) -> Option<Self> {
        if self.started != own.age {
            return None;
        }
        self.started = world.age;
        Some(self)
    }

    /// Multi-return-stroke envelope: bright primary stroke, two fast re-strikes, ionized fade.
    pub(super) fn now(&self, air: &Air) -> LightningStrike {
        let elapsed = air.age.saturating_sub(self.started);
        let length = u64::from(self.length).max(1);
        let share = Num::ratio(elapsed.min(length), length).float();
        let pulse = if share < 0.16 {
            1.0 - 0.15 * (share / 0.16)
        } else if share < 0.26 {
            0.22
        } else if share < 0.44 {
            0.86 - 0.18 * ((share - 0.26) / 0.18)
        } else if share < 0.56 {
            0.18
        } else if share < 0.70 {
            0.54 * (1.0 - (share - 0.56) / 0.14)
        } else {
            let tail = ((share - 0.70) / 0.30).clamp(0.0, 1.0);
            0.22 * (1.0 - tail) * (1.0 - tail)
        };
        LightningStrike {
            position: vec3(self.at[0], 0, self.at[1]),
            intensity: num(pulse.clamp(0.0, 1.0)),
            is_ground: self.is_ground,
            seed: self.seed,
            age: Seconds::from_ticks(elapsed, air.rate),
        }
    }
}

/// Advance active lightning and schedule deterministic strikes when electrical activity is active.
pub(super) fn step(air: &mut Air, activity: Num) {
    if air.strike.is_some_and(|strike| strike.is_gone(air)) {
        air.strike = None;
    }
    if activity <= Num::ZERO {
        air.next_strike = 0;
        return;
    }
    let rate = u64::from(air.rate.max(1));
    if air.next_strike == 0 {
        // First strike arrives shortly after storm electrical activity starts.
        let hash = mix_u64(air.age.wrapping_add(0x51a7_c0de));
        let delay_ms = 600 + (hash % 1400);
        air.next_strike = air.age + (delay_ms * rate) / 1000;
    }
    if air.strike.is_none() && air.age >= air.next_strike {
        let hash = mix_u64(
            air.age
                .wrapping_mul(0x9e37_79b9_7f4a_7c15)
                .wrapping_add(air.travel[0].cast_unsigned()),
        );
        let h2 = mix_u64(hash ^ 0xa5a5_5a5a_f0f0_0f0f);
        let is_ground = (hash & 3) != 0; // 75% dramatic cloud-to-ground bolts, 25% sheet flashes.
        // Place strikes across the surrounding valley (25..115 m) so bolts land in view.
        let angle_idx = (hash >> 8) % 360;
        let dist = 28 + ((hash >> 20) % 85) as i32;
        let angle = crate::Angle::degrees(Num::from(angle_idx as i32));
        let x = (angle.sin() * Num::from(dist)).round().to_i32();
        let z = (-angle.cos() * Num::from(dist)).round().to_i32();
        let length = Seconds::lit(STRIKE_SECONDS)
            .ticks(air.rate)
            .clamp(4, u64::from(u16::MAX));
        air.strike = Some(ActiveStrike {
            at: [x, z],
            started: air.age,
            length: u16::try_from(length).unwrap_or(22),
            seed: (h2 & 0xffff_ffff) as u32,
            is_ground,
        });
        // Higher activity strikes more often: ~2.0..4.5 s at 1.0, ~6..12 s at 0.35.
        let inv = (Num::ONE / activity.max(num(0.15))).min(num(6.0)).float();
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "positive delay in milliseconds"
        )]
        let gap_ms = ((1800.0 + (h2 % 2600) as f32) * inv) as u64;
        air.next_strike = air.age + (gap_ms * rate) / 1000;
    }
}

impl Weather {
    /// Trigger an immediate deterministic cloud-to-ground lightning strike at `at`.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// let mut weather = Weather::thunderstorm();
    /// weather.strike_lightning(vec3(15, 0, -50));
    /// assert!(weather.lightning_now().is_some());
    /// ```
    pub fn strike_lightning(&mut self, at: Vec3) {
        let length = Seconds::lit(STRIKE_SECONDS)
            .ticks(self.air.rate)
            .clamp(4, u64::from(u16::MAX));
        let hash = mix_u64(
            self.air
                .age
                .wrapping_add(u64::from(at.x.to_i32().cast_unsigned()).wrapping_mul(131))
                .wrapping_add(u64::from(at.z.to_i32().cast_unsigned()).wrapping_mul(977)),
        );
        self.air.strike = Some(ActiveStrike {
            at: [at.x.round().to_i32(), at.z.round().to_i32()],
            started: self.air.age,
            length: u16::try_from(length).unwrap_or(22),
            seed: ((hash & 0xffff_ffff) as u32).max(1),
            is_ground: true,
        });
    }

    /// The active lightning strike or sheet flash at this tick, if one is flashing.
    ///
    /// ```
    /// use thrum::Weather;
    /// assert!(Weather::fair().lightning_now().is_none());
    /// ```
    pub fn lightning_now(&self) -> Option<LightningStrike> {
        self.air
            .strike
            .filter(|strike| !strike.is_gone(&self.air))
            .map(|strike| strike.now(&self.air))
    }
}
