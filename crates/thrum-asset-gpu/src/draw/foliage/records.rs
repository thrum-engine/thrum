//! Packed instance and wind records shared by staging, coverage and the drawing passes.

use super::spatial;
use crate::foliage::Cover;
use bytemuck::{Pod, Zeroable};
use thrum_render::contribution::EffectTime;

pub(super) const IMPOSTOR_CUTOFF: f32 = 0.5;

pub(super) const STRIDE: u64 = size_of::<Instance>() as u64;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(in crate::draw) struct Instance {
    pub(in crate::draw) model: [[f32; 4]; 4],
    pub(in crate::draw) phase: f32,
    /// The planting's unorm8 RGB in the low three bytes, and [`CORRESPONDS`].
    pub(in crate::draw) colour_history: u32,
    /// Unorm16 `[lo, hi, sink, previous sink]`: the tier's coverage interval and its current and
    /// retained terminal root-sink weights. Two 32-bit words.
    pub(in crate::draw) cover: [u16; 4],
}

/// Set in [`Instance::colour_history`] when the previous submitted frame drew the plant.
const CORRESPONDS: u32 = 1 << 24;

pub(super) fn colour_history(colour: u32, corresponds: bool) -> u32 {
    colour | if corresponds { CORRESPONDS } else { 0 }
}

pub(super) fn unorm16(value: f32) -> u16 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the unorm16 range before rounding"
    )]
    let quantized = (value.clamp(0.0, 1.0) * 65535.0).round() as u16;
    quantized
}

impl Instance {
    /// Build an instance from a bind-time prepared placement without deriving any transform.
    pub(in crate::draw) fn from_prepared(
        plant: &spatial::PreparedPlant,
        corresponds: bool,
        cover: Cover,
        previous_sink: f32,
    ) -> Self {
        Self {
            model: plant.model,
            phase: plant.phase,
            colour_history: colour_history(plant.colour, corresponds),
            cover: [
                unorm16(cover.lo),
                unorm16(cover.hi),
                unorm16(cover.sink),
                unorm16(previous_sink),
            ],
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Sample {
    pub(super) current: [f32; 4],
    pub(super) previous: [f32; 4],
}

#[derive(Clone, Copy)]
pub(super) struct History {
    pub(super) clock: EffectTime,
    pub(super) value: [f32; 3],
}

impl History {
    #[expect(
        clippy::cast_precision_loss,
        reason = "bounded wind clock does not store unbounded time"
    )]
    pub(super) fn new(clock: EffectTime, wind: [f32; 2]) -> Self {
        // Wave rates in WGSL are rational multiples of 0.01 radians/sec. Only wrap at a
        // common period for all three waves (including 2.8 * 1.65 = 4.62).
        let period = std::f64::consts::TAU * 100.0;
        let ticks = clock.tick.saturating_sub(1) as f64 + f64::from(clock.alpha);
        let seconds = (ticks * clock.tick_duration.as_secs_f64()).rem_euclid(period);
        #[expect(
            clippy::cast_possible_truncation,
            reason = "wrap bounds the encoded seconds"
        )]
        let seconds = seconds as f32;
        Self {
            clock,
            value: [wind[0], wind[1], seconds],
        }
    }

    pub(super) fn same_timeline(self, other: Self) -> bool {
        self.clock.epoch == other.clock.epoch && self.clock.timeline == other.clock.timeline
    }
}

/// A tier's coverage interval as two unorm16 halves of one word: `lo` low, `hi` high, as WGSL's
/// `unpack2x16unorm` reads it.
fn pack_cover(cover: Cover) -> u32 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped to the unorm16 range before rounding"
    )]
    let unorm = |v: f32| (v.clamp(0.0, 1.0) * 65535.0).round() as u32;
    unorm(cover.lo) | (unorm(cover.hi) << 16)
}

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(in crate::draw) struct ImpostorInstanceGpu {
    pub(in crate::draw) model0: [f32; 4],
    pub(in crate::draw) model1: [f32; 4],
    pub(in crate::draw) model2: [f32; 4],
    pub(in crate::draw) model3: [f32; 4],
    pub(in crate::draw) phase_flags: [f32; 4],
    pub(in crate::draw) view_indices: [u32; 4],
    /// Three view weights, then the planting's packed 24-bit colour as a whole number, which
    /// `f32` holds exactly.
    pub(in crate::draw) view_weights: [f32; 4],
}

impl ImpostorInstanceGpu {
    pub(in crate::draw) fn from_prepared(
        plant: &spatial::PreparedPlant,
        tri: [u32; 3],
        weights: [f32; 3],
        history_valid: bool,
        cover: Cover,
    ) -> Self {
        Self {
            model0: plant.model[0],
            model1: plant.model[1],
            model2: plant.model[2],
            model3: plant.model[3],
            phase_flags: [
                plant.phase,
                f32::from(u8::from(history_valid)),
                IMPOSTOR_CUTOFF,
                plant.scale,
            ],
            view_indices: [tri[0], tri[1], tri[2], pack_cover(cover)],
            #[expect(
                clippy::cast_precision_loss,
                reason = "a 24-bit colour is exact in f32"
            )]
            view_weights: [weights[0], weights[1], weights[2], plant.colour as f32],
        }
    }
}
