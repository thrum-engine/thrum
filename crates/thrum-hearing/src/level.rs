//! The sampling rate and scale shared by the recorder, meters and reports.

/// Frames a second, as every mix of Thrum has them.
pub const RATE: u32 = 48_000;

/// The level of silence in this crate's reports, in LUFS or decibels. The standard has none lower.
pub const SILENCE: f32 = -70.0;

/// Mean square to decibels, and no lower than [`SILENCE`] less 30.
#[must_use]
pub fn decibels(power: f64) -> f32 {
    #[expect(clippy::cast_possible_truncation, reason = "a level in decibels")]
    let level = (10.0 * power.max(1e-10).log10()) as f32;
    level
}
