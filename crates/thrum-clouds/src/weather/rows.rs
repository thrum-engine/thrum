//! Committed row identity, refresh cadence and the discrete type table.
use thrum_cloud_model::{Parameters, Type};

/// The tick at which a row's columns were evaluated.
#[derive(Clone, Copy, Debug)]
pub struct RowStamp {
    /// Committed source tick.
    pub tick: u64,
    /// Weather time at that tick.
    pub time: f64,
    /// Controls at that tick.
    pub parameters: Parameters,
    /// Procedural share of the heaped-cloud envelope at that tick.
    pub procedural_share: f64,
}

/// How far a ramp of the weather's coverage or kind has gone between two frames.
pub(crate) fn control_change(previous: RowStamp, next: RowStamp) -> f64 {
    (next.parameters.coverage - previous.parameters.coverage)
        .abs()
        .max((next.parameters.kind - previous.parameters.kind).abs())
}

pub(crate) fn ramp_row_age(previous: RowStamp, next: RowStamp, elapsed: f64) -> f64 {
    const RAMP_CONTROL_CHANGE: f64 = 0.00005;

    let change = control_change(previous, next);
    if change == 0.0 {
        return f64::INFINITY;
    }
    // A global ramp can move the optical edge of a deck much faster than
    // local cloud evolution. Refresh the strips faster during that ramp so
    // adjacent rows do not switch wide patches between old and new opacity.
    RAMP_CONTROL_CHANGE * (elapsed / change)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "bounded ceil of the clamped row count"
)]
pub(crate) fn rows_to_update(dt: f64, age: f64, size: u32) -> u32 {
    (dt / age * f64::from(size))
        .ceil()
        .clamp(0.0, f64::from(size)) as u32
}

#[expect(
    clippy::float_cmp,
    reason = "these are discrete snapped window identities, not approximate geometric comparisons"
)]
pub(crate) fn same_origin(a: [f64; 2], b: [f64; 2]) -> bool {
    a == b
}

pub(super) fn update_rows(
    rows: &mut [RowStamp],
    stamp: RowStamp,
    elapsed: f64,
    maximum_age: f64,
    reset: bool,
) -> (u32, u32) {
    let size =
        u32::try_from(rows.len()).expect("row count is bounded by the admitted texture extent");
    let count = if reset || elapsed >= maximum_age {
        size
    } else {
        rows_to_update(elapsed, maximum_age, size)
    };
    write_oldest_rows(rows, stamp, count)
}

pub(super) fn write_oldest_rows(rows: &mut [RowStamp], stamp: RowStamp, count: u32) -> (u32, u32) {
    let size =
        u32::try_from(rows.len()).expect("row count is bounded by the admitted texture extent");
    if count == size {
        rows.fill(stamp);
        return (0, count);
    }
    // A refresh wave can straddle the end of the wrapping texture. Start at
    // its circular boundary, rather than the lowest array index of the wave;
    // the latter skips its tail after enough revolutions and violates age.
    let oldest = rows.iter().map(|row| row.tick).min().unwrap_or(0);
    let first = rows
        .iter()
        .enumerate()
        .position(|(i, row)| {
            row.tick == oldest && rows[(i + rows.len() - 1) % rows.len()].tick != oldest
        })
        .unwrap_or(0);
    let start = u32::try_from(first).expect("selected row belongs to the admitted extent");
    for i in 0..count {
        rows[((start + i) % size) as usize] = stamp;
    }
    (start, count)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "validated and clamped type-table coordinate"
)]
pub(crate) fn resolve_type(types: &[Type], kind: f64) -> Type {
    let position = kind * (types.len() - 1) as f64;
    let i = (position.floor() as usize).min(types.len() - 2);
    let a = types[i];
    let b = types[i + 1];
    let f = position - i as f64;
    let mix = |x: f64, y: f64| x + (y - x) * f;
    Type {
        base: mix(a.base, b.base),
        depth: std::array::from_fn(|j| mix(a.depth[j], b.depth[j])),
        liquid_water: mix(a.liquid_water, b.liquid_water),
        droplet_radius: mix(a.droplet_radius, b.droplet_radius),
        deck: mix(a.deck, b.deck),
        profile: std::array::from_fn(|j| mix(a.profile[j], b.profile[j])),
    }
}
