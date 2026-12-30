//! Invocations registered at phase entry and player arrival.
use crate::{Seconds, execution::Invocation, rule::access::Signature};

/// Prepared phase duration.
///
/// ```
/// use thrum::__derive::Duration;
/// let _ = Duration::Fixed(thrum::seconds(2));
/// ```
#[doc(hidden)]
pub enum Duration {
    /// A fixed phase duration.
    /// ```
    /// let _ = thrum::__derive::Duration::Fixed(thrum::seconds(2));
    /// ```
    Fixed(
        /// The fixed interval.
        /// ```
        /// let _ = thrum::__derive::Duration::Fixed(thrum::seconds(2));
        /// ```
        Seconds,
    ),
    /// A duration calculated from the world on phase entry.
    /// ```
    /// use thrum::{__derive::{Duration, ScheduledFunction}, seconds};
    /// let _ = Duration::Read((|| seconds(2)).schedule());
    /// ```
    ///
    /// A callback compiled for one immediate call cannot set a phase duration.
    /// ```compile_fail,E0308
    /// use thrum::{prelude::*, __derive::{Duration, PhaseDuration, RuleFunction}};
    /// #[derive(Phase)] enum Round { Ready, Running }
    /// struct Counter;
    /// impl PhaseDuration<()> for Counter {
    ///     fn duration(self) -> Duration {
    ///         let mut calls = 0;
    ///         Duration::Read((move || { calls += 1; seconds(calls) }).compile())
    ///     }
    /// }
    /// let mut scene = Scene::<()>::default();
    /// scene.phases(Round::Ready);
    /// scene.phase(Round::Ready).lasts(Counter).then(Round::Running);
    /// ```
    Read(
        /// The function prepared for entry.
        /// ```
        /// use thrum::{__derive::{Duration, ScheduledFunction}, seconds};
        /// let _ = Duration::Read((|| seconds(2)).schedule());
        /// ```
        Invocation<Seconds>,
    ),
}

/// Prepared character spawn, used by the scene schedule.
#[doc(hidden)]
///
/// ```
/// use thrum::__derive::{PlayerSpawn, SpawnCallback};
/// let _spawn: SpawnCallback = (|| ()).prepare();
/// ```
pub struct SpawnCallback {
    pub(crate) name: &'static str,
    pub(crate) signature: Signature,
    pub(crate) invoke: Invocation<()>,
    pub(crate) prefab: Option<u128>,
}
