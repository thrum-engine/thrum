//! The handoff between a game clock and the lane that drives it.

use std::time::Duration;

use crate::{ClockSample, WorldEpoch};

use super::snapshot::SnapshotId;

/// A publication's payload and its matching authority identity travel together.
pub struct WorldPublication<P> {
    /// Exact committed endpoint identity.
    pub id: SnapshotId,
    /// Replay branch; equal numeric ticks on different branches are distinct.
    pub timeline: u64,
    /// Immutable, cheaply cloned page lease.
    pub page: P,
}

/// One owner update. Counts are increments; the lane accumulates them for readers.
pub struct WorldUpdate<P> {
    /// Committed authority epoch.
    pub epoch: WorldEpoch,
    /// Committed authority tick.
    pub tick: u64,
    /// Replay branch generation.
    pub timeline: u64,
    /// Read-only phase sample from the owner's clock.
    pub clock: ClockSample,
    /// Updates committed by this call.
    pub completed_ticks: u32,
    /// Updates still due after this call.
    pub queued_ticks: u32,
    /// Authoritative tick callback CPU time.
    pub tick_cpu: Duration,
    /// Views omitted while authority continued.
    pub skipped_publications: u64,
    /// Optional derived output changed by this call.
    pub projected_changes: usize,
    /// Cumulative loss of optional derived output.
    pub projection_lost_ticks: u64,
    /// First refused tick count, if the clock overloaded.
    pub overload: Option<u64>,
    /// New page, or `None` when optional publication is busy or unchanged.
    pub publication: Option<WorldPublication<P>>,
    /// Delay to the next authority wake, measured from this call's input time.
    pub next_due: Option<Duration>,
}

/// Progress from one inline drive or since a resident reader's previous poll.
#[derive(Clone, Copy, Debug)]
pub struct WorldAdvance {
    /// Latest authority tick, even when publication is unavailable.
    pub tick: u64,
    /// First refused tick count after overload. The clock retains it until resume.
    pub overload: Option<u64>,
    /// Ticks committed during this drive or since the preceding poll.
    pub completed_ticks: u32,
    /// Due ticks remaining.
    pub queued_ticks: u32,
    /// Optional derived changes during this drive or since the preceding poll.
    pub projected_changes: usize,
    /// Cumulative optional output loss.
    pub projection_lost_ticks: u64,
    /// Views omitted during this drive or since the preceding poll.
    pub skipped_publications: u64,
    /// A page appeared without a new committed tick.
    pub recovered_publication: bool,
    /// Tick callback CPU during this drive or since the preceding poll.
    pub tick_cpu: Duration,
}

#[cfg(not(target_arch = "wasm32"))]
/// A game-owned clock and rules task moved into the resident engine lane.
/// Continuous controls replace one sampled state; discrete actions use the
/// game's admitted input path and must never be coalesced here.
pub trait WorldTask: Send + 'static {
    /// Already validated continuous control state.
    type Control: Copy + Send + Sync + 'static;
    /// Immutable publication lease.
    type Page: Clone + Send + Sync + 'static;
    /// Game's authority failure, retained intact across the worker and cloned fault handles.
    type Error: std::error::Error + Send + Sync + 'static;

    /// Validate a control before it enters the mailbox.
    /// # Errors
    /// Refuses invalid game-authored input without changing held controls.
    fn validate_control(control: Self::Control) -> Result<(), Self::Error>;
    /// Preserve the game's authoritative control equality rule.
    fn same_control(left: Self::Control, right: Self::Control) -> bool;
    /// Capture the initial endpoint and clock without advancing the world.
    /// # Errors
    /// Returns setup or initial-publication failure.
    fn initial(&mut self) -> Result<WorldUpdate<Self::Page>, Self::Error>;
    /// Apply one validated control replacement before the next world update.
    /// # Errors
    /// Returns an authority failure without mutating the shared mailbox.
    fn apply_control(&mut self, control: Self::Control) -> Result<(), Self::Error>;
    /// Advance the same authoritative clock and rules at monotonic `now`.
    /// # Errors
    /// Returns the task's authoritative failure.
    fn advance(&mut self, now: Duration) -> Result<WorldUpdate<Self::Page>, Self::Error>;
    /// Stop new time admission at the last observed sample, retaining accepted
    /// ticks for ordinary bounded advances. Repeated pause is idempotent.
    fn pause(&mut self);
    /// Resume a drained task at worker-observed time. Already running is an
    /// idempotent success without changing its origin or phase.
    /// # Errors
    /// Refuses an invalid transition without changing the task's clock.
    fn resume(&mut self, now: Duration) -> Result<(), Self::Error>;
}
