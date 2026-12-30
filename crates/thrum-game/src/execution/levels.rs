//! Lend the current level to a rule and submit its edits at the barrier.

#[cfg(not(thrum_flat))]
mod deep;

use crate::{
    Error, Level2d, LevelMut2d, Placed, Result, level::LevelEditLoan, space::looked::Looked,
};

use super::params::{Context, Param, ParameterList, ReadContext, ReadOnly};

#[doc(hidden)]
///
/// ```
/// use thrum::prelude::*;
/// let _scratch = <Level2d as thrum::__derive::Param>::State::default();
/// ```
#[derive(Default)]
pub struct LevelLoan(Looked);

// SAFETY: Only the immutable compiled collision is lent for the rule.
#[expect(unsafe_code, reason = "trusted SDK fixed-collision adapter")]
unsafe impl Param for Level2d<'_> {
    type State = LevelLoan;
    type Item<'t> = Level2d<'t>;

    fn describe(_: &str, _: &mut ParameterList) {}
    fn read(_: &mut Self::State, _: &ReadContext<'_>) -> Result {
        Ok(())
    }
    fn item<'t>(state: &'t mut Self::State, context: &'t ReadContext<'_>) -> Self::Item<'t> {
        let environment = &context.candidate.state.environment;
        Level2d::view(
            &environment.level_built.0,
            &environment.level,
            Some(context.candidate.requests.as_ref()),
            context.tick.dt(),
        )
        .count_with(&state.0)
    }
    fn journal(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        state.0.tell(context.world.as_deref());
        Ok(())
    }
}
impl ReadOnly for Level2d<'_> {}

// SAFETY: Each invocation lends only its own exclusive edit batch.
#[expect(unsafe_code, reason = "trusted SDK level edit adapter")]
unsafe impl Param for LevelMut2d<'_> {
    type State = LevelEditLoan;
    type Item<'t> = LevelMut2d<'t>;

    fn describe(name: &str, list: &mut ParameterList) {
        list.writer::<crate::rule::access::LevelWrites>(name);
    }
    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        state.prepare(context.tick.number().0);
        Ok(())
    }
    fn item<'t>(state: &'t mut Self::State, context: &'t ReadContext<'_>) -> Self::Item<'t> {
        let candidate = context.candidate;
        state.view(
            &candidate.state.environment.level,
            &candidate.tiles,
            &candidate.content.tiles,
            candidate.level_limit,
            candidate.requests.as_ref(),
            &candidate.level_order,
        )
    }
    fn write(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        let candidate = &mut *context.candidate;
        let environment = &mut candidate.state.environment;
        state.apply(
            &mut environment.level,
            &mut environment.level_built,
            &mut candidate.derived.level_cache,
            candidate.state.stage.scene,
            &candidate.tiles,
            &candidate.content.tiles,
            &candidate.notes,
        )?;
        candidate.glyphs.extend(state.placements());
        Ok(())
    }
}

// SAFETY: The glyph callback lends a copy of its placement.
#[expect(unsafe_code, reason = "trusted SDK glyph adapter")]
unsafe impl Param for Placed {
    type State = Option<Self>;
    type Item<'t> = Self;

    fn describe(name: &str, list: &mut ParameterList) {
        list.0.0.push(crate::rule::access::Parameter::GlyphIdentity(
            name.to_owned(),
        ));
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        *state = Some(context.candidate.placed.ok_or_else(|| {
            Error::refused(
                "T0610",
                context.name,
                "Placed is only available to a glyph spawn",
                "Use this function in Tileset::spawns.",
            )
        })?);
        Ok(())
    }

    fn item(state: &mut Self::State, _: &ReadContext<'_>) -> Self {
        state.expect("prepared glyph placement")
    }
}

impl ReadOnly for Placed {}
