//! Invocations registered at phase entry and player arrival.
use crate::{
    Seconds,
    rule::{Invocation, access::Signature},
};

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
    /// use thrum::{__derive::{Duration, RuleFunction}, seconds};
    /// let _ = Duration::Read((|| seconds(2)).compile());
    /// ```
    Read(
        /// The function prepared for entry.
        /// ```
        /// use thrum::{__derive::{Duration, RuleFunction}, seconds};
        /// let _ = Duration::Read((|| seconds(2)).compile());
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
