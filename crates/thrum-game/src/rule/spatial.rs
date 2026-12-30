//! Prepare read-only spatial parameters. Only the adapter knows the
//! candidate, its rule bindings, and the scene's explicit membership.

use thrum_core::sim::WorldRead;

use super::{
    access::{Bindings, Parameter},
    params::{Context, Param, ParameterList, ReadContext, ReadOnly},
};
use crate::{
    Result, Space3d,
    entity::family::Tree,
    space3d::{Input, Space3dLoan},
};

impl Bindings {
    pub(crate) fn spatial3d<'a>(&'a self, world: &'a WorldRead<'_>, tree: &'a Tree) -> Input<'a> {
        Input::new(world, tree, self.read(), self.read())
    }
}

#[expect(
    unsafe_code,
    reason = "space copies rule-entry rows before any parameter is lent"
)]
// SAFETY: Space holds only its own immutable copies, declared as rule-entry reads.
unsafe impl Param for Space3d<'_> {
    type State = Space3dLoan;
    type Item<'t> = Space3d<'t>;

    fn describe(_: &str, list: &mut ParameterList) {
        list.0.0.push(Parameter::Space3d);
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        *state = Space3dLoan::default();
        let world = context.world.expect("space snapshot before rule loans");
        let candidate = context.candidate;
        // A scene can start while the previous scene's entities still
        // occupy the world. The scene's explicit list wins then.
        let subset = (candidate.entities_valid && !candidate.lists_world(world))
            .then_some(context.entities.as_slice());
        let input = context
            .bindings
            .spatial3d(world, &candidate.state.hierarchy.tree);
        let mut rows = candidate.derived.space3d.lock().expect("rule-entry space");
        *state = Space3dLoan::read(
            &mut rows,
            input,
            subset,
            candidate.state.environment.level3d.collision(),
            context.tick.dt(),
            candidate.refusals(),
        )?;
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> Self::Item<'t> {
        state.view()
    }

    fn journal(state: &mut Self::State, _: &mut Context<'_, '_>) -> Result {
        // Leave the reusable snapshots in the shared store when the rule ends.
        *state = Space3dLoan::default();
        Ok(())
    }
}

impl ReadOnly for Space3d<'_> {}
