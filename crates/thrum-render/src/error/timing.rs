//! Reasons why a batch or a timing operation could not complete.

/// Why a gathered GPU timestamp batch produced no timing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimingRefusal {
    /// A counter was zero.
    Zero,
    /// A counter was the backend error sentinel.
    Sentinel,
    /// A pass ended before it began.
    Inverted,
    /// A pair replays counters from an earlier batch.
    Repeated,
    /// The batch belonged to a device that was replaced.
    RetiredDevice,
    /// The frame encoder was abandoned before it was submitted.
    Discarded,
    /// Render completion or query readback failed.
    Readback,
    /// The recorded pass layout or frame identity did not agree with the frame.
    Layout,
    /// Consumers still hold every prepared timing record for this slot.
    ReportsHeld,
    /// The render completed while its slot's report storage still held an
    /// earlier report, so the optional report was not resolved.
    ReportCapacity,
}

impl TimingRefusal {
    pub(crate) const ALL: [Self; Self::ReportCapacity as usize + 1] = [
        Self::Zero,
        Self::Sentinel,
        Self::Inverted,
        Self::Repeated,
        Self::RetiredDevice,
        Self::Discarded,
        Self::Readback,
        Self::Layout,
        Self::ReportsHeld,
        Self::ReportCapacity,
    ];
}

/// Expected timing admission or lifecycle failures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TimingError {
    /// Zero/overflowing query count or invalid timestamp period.
    InvalidCapacity,
    /// The enabled device has no timestamp counter set.
    TimestampQueriesUnavailable,
    /// Metal has no room for the requested timestamp query sets in this process.
    TimestampQuerySetsExhausted,
    /// All reserved pass pairs are used.
    Capacity,
    /// Pending readback cannot be overwritten or resolved twice.
    Busy,
    /// Mapping failed, e.g. on device loss. Recreate on the next generation.
    MapFailed,
    /// An old device callback/batch cannot publish into the current generation.
    StaleGeneration,
    /// Timestamp order or sentinel was invalid; never fabricate a duration.
    InvalidTimestamp {
        /// Reason the raw pair is unusable.
        reason: TimingRefusal,
        /// Raw beginning counter.
        start: u64,
        /// Raw ending counter.
        end: u64,
    },
}

impl std::fmt::Display for TimingError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidCapacity => f.write_str("Timestamp query capacity or period is invalid"),
            Self::TimestampQueriesUnavailable => f.write_str("Timestamp queries are unavailable"),
            Self::TimestampQuerySetsExhausted => {
                f.write_str("Metal process ran out of timestamp query sets")
            }
            Self::Capacity => f.write_str("All timestamp query pairs are in use"),
            Self::Busy => f.write_str("A timestamp readback is already pending"),
            Self::MapFailed => f.write_str("Timestamp readback mapping failed"),
            Self::StaleGeneration => {
                f.write_str("Timestamp batch belongs to a retired device generation")
            }
            Self::InvalidTimestamp { reason, start, end } => {
                write!(
                    f,
                    "Invalid timestamp interval from {start} to {end}: {reason:?}"
                )
            }
        }
    }
}

impl std::error::Error for TimingError {}
