//! A scene compiles its named deal functions alongside the other rule callbacks.
//! Offers retain their identity and choices, never the callbacks themselves.

use super::{Deal, Deals, Function, Group, Invocation, ReadFunction, RuleIdentity};
use crate::{Data, Offer, data::value::ValueRef, names::registered};
use std::{any::TypeId, sync::Arc};

impl<T: Data> Offer<T> {
    /// Deal the choices by name when a player's hand reaches the front.
    ///
    /// ```
    /// fn cards() -> [u32; 2] { [2, 1] }
    /// let _ = thrum::Offer::to_each_player().choices_with(cards);
    /// ```
    #[must_use]
    #[expect(
        clippy::needless_pass_by_value,
        reason = "use the same function-item registration syntax as scene.deals"
    )]
    pub fn choices_with<M, I: IntoIterator<Item = T> + 'static>(
        self,
        callable: impl ReadFunction<M, I> + 'static,
    ) -> Self {
        fn identify<F: 'static>(_: &F) -> (&'static str, Option<TypeId>) {
            (registered::<F>(), RuleIdentity::of::<F>().id())
        }
        let (name, identity) = identify(&callable);
        self.dealt_by(name, identity)
    }
}

impl<F, M, T, I> Deals<Function<(M, T, I)>> for F
where
    F: ReadFunction<M, I>,
    T: Data,
    I: IntoIterator<Item = T> + 'static,
{
    fn collect(self, deals: &mut Vec<Deal>) {
        let mut source = self.schedule();
        source.signature.include_data::<T>();
        deals.push(Deal {
            registration: source
                .identity
                .id()
                .map(|id| crate::input::offer::RegisteredDeal::of::<T>(source.name, id)),
            callback: Invocation {
                name: source.name,
                identity: source.identity,
                signature: source.signature.clone(),
                stream: source.stream,
                invoke: Box::new(move |context, parts, ()| {
                    Ok(source
                        .call(context, parts)?
                        .into_iter()
                        .map(|value| -> ValueRef { Arc::new(value) })
                        .collect())
                }),
            },
        });
    }
}

macro_rules! tuples {
    ($(($($item:ident $marker:ident $index:tt),+)),+ $(,)?) => {$(
        impl<$($item, $marker),+> Deals<Group<($($marker,)+)>> for ($($item,)+)
        where $($item: Deals<$marker>,)+
        {
            fn collect(self, deals: &mut Vec<Deal>) { $(self.$index.collect(deals);)+ }
        }
    )+};
}
tuples!((A MA 0, B MB 1), (A MA 0, B MB 1, C MC 2), (A MA 0, B MB 1, C MC 2, D MD 3));
