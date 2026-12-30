//! A small roster always uses the original four counts. Widen it only
//! after a further seat has actually been occupied.
use crate::player::{FIRST_SEATS, SEAT_COUNT};
pub(super) type SeatCounts = [u32; SEAT_COUNT];

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error};

pub(super) fn serialize<S: Serializer>(
    counts: &SeatCounts,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    counts[..used(counts)].serialize(serializer)
}

pub(super) fn deserialize<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<SeatCounts, D::Error> {
    let kept = Vec::<u32>::deserialize(deserializer)?;
    if kept.len() != FIRST_SEATS && kept.len() != SEAT_COUNT {
        return Err(D::Error::custom("a record counts four seats or all"));
    }
    let mut counts = SeatCounts::default();
    counts[..kept.len()].copy_from_slice(&kept);
    Ok(counts)
}

/// How many seats a record of these counts names.
pub(super) fn used(counts: &SeatCounts) -> usize {
    let further = counts[FIRST_SEATS..].iter().any(|count| *count != 0);
    if further { SEAT_COUNT } else { FIRST_SEATS }
}
