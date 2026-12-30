//! The width of a roster in memory and on the wire.

pub(crate) const SEAT_COUNT: usize = 16;

/// The seats every world has had since matches held four, and all that a game has which says nothing of a match.
///
/// Whatever is kept for each seat is written for these as it always was. What further seats hold is written behind
/// it once somebody has sat there, so a world of four keeps its bytes and its digest.
pub(crate) const FIRST_SEATS: usize = 4;

/// The people who can play at one machine.
pub(crate) const PLACES: usize = 4;
