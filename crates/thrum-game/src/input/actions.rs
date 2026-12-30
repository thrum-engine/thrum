//! Contracts for generated action maps, shared or local to a screen.
use super::packet::{Admission, Cursor, OriginalField};
use crate::Data;
#[cfg(feature = "dev")]
use crate::Result;

/// A map of actions shared with deterministic rules.
///
/// ```
/// use thrum::{Actions, Stick};
/// #[derive(Actions)] struct Steer { #[bind(Keys::WASD)] walk: Stick }
/// assert_eq!(Steer::default().walk, Stick::ZERO);
/// ```
#[diagnostic::on_unimplemented(
    message = "T0230: action map `{Self}` is unavailable to rules",
    note = "Use #[derive(Actions)] for shared input; read #[derive(LocalActions)] only from the screen."
)]
pub trait Actions: Data + super::device::ScreenActions + Default {
    #[doc(hidden)]
    ///
    /// ```
    /// fn bits<A: ::thrum::Actions>() -> usize { A::AXIS_BITS }
    /// ```
    const AXIS_BITS: usize;
    #[doc(hidden)]
    ///
    /// ```
    /// fn bytes<A: ::thrum::Actions>() -> usize { A::ACTION_BYTES }
    /// ```
    const ACTION_BYTES: usize;
    /// Each shared field in the order a frame holds them: its name, the identity of its value, and
    /// the axis bits and action bytes it takes.
    #[doc(hidden)]
    ///
    /// ```
    /// fn fields<A: ::thrum::Actions>() -> usize { A::SLOTS.len() }
    /// ```
    const SLOTS: &'static [(&'static str, u128, usize, usize)];
    /// The field identities used before the digest epoch changed, in the same order as the slots.
    #[doc(hidden)]
    ///
    /// ```
    /// fn former<A: ::thrum::Actions>() -> usize { A::FORMER_VALUES.len() }
    /// ```
    const FORMER_VALUES: &'static [u128] = &[];
    /// Room for each field before materials acquired shader parameters.
    /// ```
    /// fn rooms<A: ::thrum::Actions>() -> usize { A::ORIGINAL_FIELDS.len() }
    /// ```
    #[doc(hidden)]
    const ORIGINAL_FIELDS: &'static [OriginalField] = &[];
    /// Each bound field and what it is: `button`, `axis`, `stick` or `heading`.
    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_kinds() -> &'static [(&'static str, &'static str)] {
        &[]
    }
    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn dev_control(
        &mut self,
        field: &str,
        _: &crate::ids::action::ActionEdit,
        _: Option<&super::device::DeviceInput<'_>>,
    ) -> Result<crate::ids::action::ActionEdit> {
        Err(crate::Error::invalid(field, "no input action by that name"))
    }

    /// Stable sampled wire layout, independent of local device bindings.
    #[doc(hidden)]
    ///
    /// ```
    /// fn wire_schema<A: thrum::Actions>() -> u128 { A::WIRE_SCHEMA }
    /// ```
    const WIRE_SCHEMA: u128 = Self::SCHEMA_ID;

    /// Write the sampled fields in declaration order.
    #[doc(hidden)]
    ///
    /// ```
    /// fn write<A: ::thrum::Actions>(value: &A, cursor: &mut thrum::__derive::InputCursor<'_>) {
    ///     value.pack(cursor);
    /// }
    /// ```
    fn pack(&self, output: &mut Cursor<'_>);
    /// Read the sampled fields in declaration order.
    #[doc(hidden)]
    ///
    /// ```
    /// fn read<A: ::thrum::Actions>(value: &mut A, cursor: &mut thrum::__derive::InputCursor<'_>) {
    ///     value.unpack(cursor);
    /// }
    /// ```
    fn unpack(&mut self, input: &mut Cursor<'_>);
    /// Derive this tick's fields from a complete, repeated or idle sample.
    #[doc(hidden)]
    ///
    /// ```
    /// fn apply<A: ::thrum::Actions>(value: &mut A, sample: &A, last: &mut A) {
    ///     value.admit(sample, last, thrum::__derive::InputAdmission::Sample);
    /// }
    /// ```
    fn admit(&mut self, sample: &Self, last: &mut Self, admission: Admission);
    /// Let go of the harness's one-tick presses.
    #[doc(hidden)]
    ///
    /// ```
    /// fn release<A: ::thrum::Actions>(value: &mut A) { value.finish_sample(); }
    /// ```
    fn finish_sample(&mut self);
    /// Continue sampling from a restored input baseline.
    #[doc(hidden)]
    ///
    /// ```
    /// fn restore<A: ::thrum::Actions>(value: &mut A, admitted: &A, last: &A) { value.resume_sample(admitted, last); }
    /// ```
    fn resume_sample(&mut self, admitted: &Self, last: &Self);
    /// Add a test's own controls to a sample of the screen's devices, as one more device bound to
    /// each action.
    #[doc(hidden)]
    ///
    /// ```
    /// fn add<A: ::thrum::Actions>(sample: &mut A, controls: &A) { sample.combine_controls(controls); }
    /// ```
    fn combine_controls(&mut self, controls: &Self);
    /// Whether one of its buttons went down or up this tick.
    #[doc(hidden)]
    ///
    /// ```
    /// fn pressed<A: ::thrum::Actions>(value: &A) -> bool { value.changed_by_a_press() }
    /// ```
    fn changed_by_a_press(&self) -> bool;
}

/// A map of actions available to the local screen.
///
/// ```
/// use thrum::{Button, LocalActions};
/// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] close: Button }
/// assert!(!Menu::default().close.held);
/// ```
pub trait LocalActions: super::device::ScreenActions + Default {}
