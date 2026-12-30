//! One reading of the air for independent strike and cloud calculations.
//! Neither calculation can advance the wind or change the weather clock.
use crate::{Num, Seconds, num};

#[derive(Clone, Copy)]
pub(super) struct Moment {
    pub(super) age: u64,
    pub(super) rate: u32,
    pub(super) travel: [i64; 2],
}

impl Moment {
    /// How far the clouds have been carried, in `PARTS` of a metre. They are high, where the wind is
    /// about twice what it is at the ground.
    pub(super) fn carried(self) -> [i64; 2] {
        self.travel.map(|axis| axis.wrapping_mul(2))
    }
}
/// Parts of a metre in which the air's travel is counted.
pub(super) const PARTS: i64 = 65_536;

/// How many ticks of another rate take as long as these.
pub(super) fn in_rate(ticks: u64, from: u32, to: u32) -> u64 {
    if from == to {
        ticks
    } else {
        Seconds::from_ticks(ticks, from).ticks(to)
    }
}

/// The value at `at` on the line through these points.
pub(super) fn along(points: &[(f32, f32)], at: Num) -> Num {
    let mut value = num(points[0].1);
    for pair in points.windows(2) {
        let [(from, start), (to, end)] = [pair[0], pair[1]];
        value += num(end - start) * part(at, from, to);
    }
    value
}

/// How far `share` is through the part of a turn from `start` to `end`.
pub(super) fn part(share: Num, start: f32, end: f32) -> Num {
    ((share - start) / (num(end) - start)).clamp(Num::ZERO, Num::ONE)
}
