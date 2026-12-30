//! The marker spelling shared by the reader, writer and diagnostics.

/// The most characters a marker has.
pub const MAX_MARKER_LEN: usize = 160;

/// Marker version this crate writes and reads.
pub(crate) const VERSION: u32 = 1;

pub(super) const PREFIX: &str = "thrum";

/// Steps a point's share is kept in. A click on any pixel of an extent up to this size survives
/// the round trip.
pub(super) const POINT_STEPS: u32 = 100_000;

/// The shorter of the two texts that read back as exactly `value`.
pub(super) fn shortest(value: f64) -> String {
    let plain = value.to_string();
    let scientific = format!("{value:e}");
    if scientific.len() < plain.len() {
        scientific
    } else {
        plain
    }
}
