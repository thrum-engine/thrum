//! Deterministic lightning strikes and sheet flashes driven by [`Weather`].
//!
//! Strikes run on the world's air clock so replays, rewinds, saves, and multiplayer peers see the
//! exact same bolts and flashes on the exact same ticks.

use super::{Air, Weather, in_rate};
use crate::{Data, Num, Seconds, Vec3, num, vec3};

/// How long one strike flashes through its three return strokes, in seconds.
const STRIKE_SPAN_SECONDS: f32 = 0.27;
const STRIKE_SECONDS: f64 = STRIKE_SPAN_SECONDS as f64;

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

/// Rapid 3-pulse return-stroke discharge envelope over [`STRIKE_SPAN_SECONDS`]:
/// - `0.00..0.05 s`: primary stroke snaps to `1.0` and drops rapidly to `0.22`
/// - `0.06..0.13 s`: 2nd return stroke re-flashes sharply to `0.92` and decays quickly to `0.15`
/// - `0.14..0.21 s`: 3rd flutter stroke snaps briefly to `0.58` and cuts cleanly to `0.0` by `0.25 s`
fn strike_envelope(elapsed_seconds: f32) -> f32 {
    let t = elapsed_seconds.max(0.0);
    if t < 0.05 {
        let u = t / 0.05;
        let rem = 1.0 - u;
        0.22 + 0.78 * rem * rem
    } else if t < 0.06 {
        0.22
    } else if t < 0.068 {
        0.92
    } else if t < 0.13 {
        let u = (t - 0.068) / 0.062;
        let rem = 1.0 - u;
        0.15 + 0.77 * rem * rem
    } else if t < 0.14 {
        0.15
    } else if t < 0.152 {
        0.58
    } else if t < 0.21 {
        let u = (t - 0.152) / 0.058;
        let rem = 1.0 - u;
        0.08 + 0.50 * rem * rem
    } else if t < 0.25 {
        let u = (t - 0.21) / 0.04;
        let rem = 1.0 - u;
        0.08 * rem * rem
    } else {
        0.0
    }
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

    /// Rapid 3-pulse return-stroke envelope on a single channel (`seed` stays constant).
    pub(super) fn now(&self, air: &Air) -> LightningStrike {
        let elapsed = air.age.saturating_sub(self.started);
        let length = u64::from(self.length).max(1);
        let share = Num::ratio(elapsed.min(length), length).float();
        let pulse = strike_envelope(share * STRIKE_SPAN_SECONDS);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn return_stroke_envelope_hits_three_distinct_peaks_and_cuts_cleanly() {
        assert!((strike_envelope(0.0) - 1.0).abs() < 1e-4);
        assert!((strike_envelope(0.05) - 0.22).abs() < 1e-4);
        assert!((strike_envelope(0.064) - 0.92).abs() < 1e-4);
        assert!((strike_envelope(0.13) - 0.15).abs() < 1e-4);
        assert!((strike_envelope(0.145) - 0.58).abs() < 1e-4);
        assert!(strike_envelope(0.25) <= 1e-5);

        // Verify tick-by-tick progression at 60 Hz keeps one channel seed and flashes 3 times.
        let mut weather = Weather::thunderstorm();
        weather.strike_lightning(vec3(24, 0, -48));
        let first = weather.lightning_now().expect("primary stroke");
        let channel_seed = first.seed;
        assert!(first.intensity >= num(0.95));

        let mut samples = Vec::new();
        for _ in 0..20 {
            if let Some(strike) = weather.lightning_now() {
                assert_eq!(strike.seed, channel_seed, "channel seed must not change");
                assert_eq!(strike.position, vec3(24, 0, -48));
                samples.push(strike.intensity.float());
            } else {
                samples.push(0.0);
            }
            weather.step();
        }
        // Finishes crisply in ~0.27 s (<= 18 ticks at 60 Hz).
        assert!(
            weather.lightning_now().is_none(),
            "strike must finish cleanly within 0.30 s"
        );
        // Primary stroke (tick 0) -> dip (tick 3) -> 2nd return stroke (tick 4) -> dip (tick 8) -> 3rd flutter (tick 9).
        assert!(samples[0] >= 0.98, "primary peak: {samples:?}");
        assert!(samples[3] <= 0.25, "first trough: {samples:?}");
        assert!(
            samples[4] >= 0.88 && samples[4] > samples[3] + 0.6,
            "second return-stroke re-flash: {samples:?}"
        );
        assert!(samples[8] <= 0.18, "second trough: {samples:?}");
        assert!(
            samples[9] >= 0.52 && samples[9] > samples[8] + 0.35,
            "third flutter stroke: {samples:?}"
        );
        assert!(samples[16] <= 0.01, "crisp cutoff by 0.27 s: {samples:?}");
    }
}
