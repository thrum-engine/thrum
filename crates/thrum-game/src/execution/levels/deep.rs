//! Lend a 3D level and notify navigation after a changed build.

use crate::{
    Level3d, LevelMut3d, Num, Result,
    execution::params::{Context, Param, ParameterList, ReadContext, ReadOnly},
    level3d::Level3dEditLoan,
};

#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// let _scratch = <Level3d as thrum::__derive::Param>::State::default();
/// ```
#[derive(Default)]
pub struct Level3dLoan;

// SAFETY: Only the immutable compiled collision is lent for the rule.
#[expect(unsafe_code, reason = "trusted SDK fixed-collision adapter")]
unsafe impl Param for Level3d<'_> {
    type State = Level3dLoan;
    type Item<'t> = Level3d<'t>;

    fn describe(_: &str, list: &mut ParameterList) {
        // Reading the compiled level needs the spatial SDK but no live spatial index.
        list.0.include_spatial(true);
    }
    fn read(_: &mut Self::State, _: &ReadContext<'_>) -> Result {
        Ok(())
    }
    fn item<'t>(_: &'t mut Self::State, context: &'t ReadContext<'_>) -> Self::Item<'t> {
        context
            .candidate
            .state
            .environment
            .level3d
            .view(Some(context.candidate.requests.as_ref()), context.tick.dt())
    }
}
impl ReadOnly for Level3d<'_> {}

// SAFETY: Each invocation lends only its own exclusive edit batch.
#[expect(unsafe_code, reason = "trusted SDK level edit adapter")]
unsafe impl Param for LevelMut3d<'_> {
    type State = Level3dEditLoan;
    type Item<'t> = LevelMut3d<'t>;

    fn describe(name: &str, list: &mut ParameterList) {
        list.writer::<crate::rule::access::Level3dWrites>(name);
    }
    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        state.prepare(context.tick.number().0, context.executor);
        Ok(())
    }
    fn item<'t>(state: &'t mut Self::State, context: &'t ReadContext<'_>) -> Self::Item<'t> {
        let candidate = context.candidate;
        state.view(
            &candidate.state.environment.level3d,
            candidate.level_limit,
            candidate.seat_limit.is_some(),
            candidate.requests.as_ref(),
        )
    }
    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        let candidate = &mut *context.candidate;
        let held = &mut candidate.state.environment.level3d;
        if let Some(after) =
            state.replacement(held, &mut candidate.derived.level3d_cache, &candidate.notes)?
        {
            if !held.same_build(&after) {
                let before = held.view(None, Num::ZERO);
                let next = after.view(None, Num::ZERO);
                candidate
                    .derived
                    .level_changed(&mut candidate.state.resources, &before, &next);
            }
            *held = after;
        }
        state.apply_stages(held)
    }
}
