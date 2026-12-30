//! Prepare read-only spatial parameters. Only the adapter knows the
//! candidate, its rule bindings, and the scene's explicit membership.

use thrum_core::{Handle, sim::WorldRead};

use super::{
    access::{Bindings, Parameter},
    params::{Context, Param, ParameterList, ReadContext, ReadOnly},
};
use crate::{
    Entity, Result, Space2d,
    entity::family::Tree,
    space::{Input as Input2d, SpaceLoan},
};
#[cfg(not(thrum_flat))]
use crate::{
    Space3d,
    space3d::{Input, Space3dLoan},
};

/// A scene can start while the previous scene's entities still occupy the world.
/// In that interval a rule must see only the entering scene's explicit members.
fn scene_subset<'a>(
    context: &'a ReadContext<'_>,
    world: &WorldRead<'_>,
) -> Option<&'a [(Entity, Handle)]> {
    let candidate = context.candidate;
    (candidate.entities_valid && !candidate.lists_world(world))
        .then_some(context.entities.as_slice())
}

impl Bindings {
    pub(crate) fn spatial2d<'a>(&'a self, world: &'a WorldRead<'_>, tree: &'a Tree) -> Input2d<'a> {
        Input2d::new(world, tree, self.read(), self.read(), self.read())
    }

    #[cfg(not(thrum_flat))]
    pub(crate) fn spatial3d<'a>(&'a self, world: &'a WorldRead<'_>, tree: &'a Tree) -> Input<'a> {
        Input::new(world, tree, self.read(), self.read())
    }
}

#[expect(
    unsafe_code,
    reason = "space copies rule-entry rows before any parameter is lent"
)]
// SAFETY: Space holds only its own immutable copies, declared as rule-entry reads.
unsafe impl Param for Space2d<'_> {
    type State = SpaceLoan;
    type Item<'t> = Space2d<'t>;

    fn describe(_: &str, list: &mut ParameterList) {
        list.0.0.push(Parameter::Space);
    }

    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        *state = SpaceLoan::default();
        let world = context.world.expect("space snapshot before rule loans");
        let candidate = context.candidate;
        let input = context
            .bindings
            .spatial2d(world, &candidate.state.hierarchy.tree);
        let mut rows = candidate.derived.space.lock().expect("rule-entry space");
        *state = SpaceLoan::read(
            &mut rows,
            input,
            scene_subset(context, world),
            candidate.state.environment.space_cell.unwrap_or_default(),
            candidate.state.environment.level_built.0.collision(),
            context.tick.dt(),
            candidate.refusals(),
        )?;
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> Self::Item<'t> {
        state.view()
    }

    fn journal(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        state.journal(context.world.as_deref());
        Ok(())
    }
}

impl ReadOnly for Space2d<'_> {}

#[cfg(not(thrum_flat))]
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
        let input = context
            .bindings
            .spatial3d(world, &candidate.state.hierarchy.tree);
        let mut rows = candidate.derived.space3d.lock().expect("rule-entry space");
        *state = Space3dLoan::read(
            &mut rows,
            input,
            scene_subset(context, world),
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

#[cfg(not(thrum_flat))]
impl ReadOnly for Space3d<'_> {}
