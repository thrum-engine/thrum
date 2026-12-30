//! Bind the family loan while the rule holds its column permits.
use super::{Family, FamilyRows, FamilyTransforms};
use crate::{
    Result,
    execution::params::{Param, ParameterList, ReadContext, ReadOnly},
    ids::LiveDirectory,
};
use std::sync::Arc;

impl FamilyRows {
    pub(in crate::run::edits) fn bind(&mut self, context: &ReadContext<'_>) {
        self.bind_candidate(context.candidate, context.entities);
    }

    pub(in crate::run::edits) fn bind_candidate(
        &mut self,
        candidate: &crate::runtime::Candidate,
        entities: &LiveDirectory,
    ) {
        self.tree.clone_from(&candidate.state.hierarchy.tree);
        self.requests.clone_from(&candidate.requests);
        self.live = Some(Arc::clone(entities));
    }
}
impl FamilyTransforms {
    pub(in crate::run::edits) fn bind(context: &ReadContext<'_>) -> Self {
        let loans = context.loans.expect("lending family transforms");
        Self {
            rows: loans.rows.expect("lending family row directory"),
            two: loans.column(),
            three: loans.column(),
        }
    }
}

// SAFETY: The adapter lends only snapshots of the transforms and the hierarchy.
#[expect(unsafe_code, reason = "read-only family parameter adapter")]
unsafe impl Param for Family<'_> {
    type State = FamilyRows;
    type Item<'t> = Family<'t>;

    fn describe(_: &str, list: &mut ParameterList) {
        list.family();
    }

    fn read(_: &mut Self::State, _: &ReadContext<'_>) -> Result {
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, context: &ReadContext<'_>) -> Self::Item<'t> {
        state.bind(context);
        Family(state, FamilyTransforms::bind(context))
    }

    fn journal(
        state: &mut Self::State,
        _: &mut crate::execution::params::Context<'_, '_>,
    ) -> Result {
        state.release_tree();
        state.release_directory();
        Ok(())
    }
}

impl ReadOnly for Family<'_> {}
