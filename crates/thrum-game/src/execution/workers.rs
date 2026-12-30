//! The threads that help with an engine's step.

use thrum_core::sim::Executor;

use crate::{
    Result,
    execution::params::{Param, ParameterList, ReadContext, ReadOnly},
};

/// The workers of a tick, as a step of the engine takes them.
#[doc(hidden)]
///
/// ```
/// let _loan = <thrum::walkers3d::Workers as thrum::__derive::Param>::State::default();
/// ```
#[derive(Clone, Copy)]
pub struct Workers(pub(crate) Executor);

// SAFETY: This parameter lends no references to a component column.
#[expect(unsafe_code, reason = "trusted SDK value adapter")]
unsafe impl Param for Workers {
    type State = ();
    type Item<'t> = Self;
    fn describe(_: &str, _: &mut ParameterList) {}
    fn read((): &mut (), _: &ReadContext<'_>) -> Result {
        Ok(())
    }
    fn item((): &mut (), context: &ReadContext<'_>) -> Self {
        Self(context.executor)
    }
}

impl ReadOnly for Workers {}
