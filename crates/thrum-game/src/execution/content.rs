//! One rule lends its own catalog for the call and releases it at the journal barrier.

use crate::content::{Catalog, Content, ContentType};
use crate::{
    Result,
    execution::params::{Param, ParameterList, ReadContext, ReadOnly},
};
use std::sync::Arc;

// SAFETY: The catalog is immutable throughout the lifetime of a rule.
#[expect(unsafe_code, reason = "trusted SDK content adapter")]
unsafe impl<T: ContentType> Param for Content<'_, T> {
    type State = Option<Arc<Catalog>>;
    type Item<'t> = Content<'t, T>;

    fn describe(_: &str, list: &mut ParameterList) {
        list.0.include_spatial(T::declares_spatial(&mut Vec::new()));
        list.content::<T>();
    }
    fn read(state: &mut Self::State, context: &ReadContext<'_>) -> Result {
        *state = Some(Arc::clone(&context.candidate.content));
        Ok(())
    }
    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> Self::Item<'t> {
        state.as_deref().expect("prepared content catalog").read()
    }
    fn journal(
        state: &mut Self::State,
        _: &mut crate::execution::params::Context<'_, '_>,
    ) -> Result {
        *state = None;
        Ok(())
    }
}

impl<T: ContentType> ReadOnly for Content<'_, T> {}
