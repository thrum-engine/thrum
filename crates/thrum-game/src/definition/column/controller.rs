//! One character's declared columns. A predicted rule cannot look up
//! another row or call back into the match that captured the character.
use super::{Bindings, Column};
use crate::{Data, data::value::ValueRef};
use std::{any::TypeId, sync::Arc};
use thrum_core::{Handle, sim::WorldRead};

#[derive(Clone, Default)]
pub(crate) struct Columns(Vec<(TypeId, Option<ValueRef>)>);

impl Columns {
    pub(crate) fn read(
        columns: &[Column],
        bindings: &Bindings,
        view: &WorldRead<'_>,
        handle: Handle,
    ) -> Self {
        Self(
            columns
                .iter()
                .map(|column| (column.type_id, (column.keep)(bindings, view, handle)))
                .collect(),
        )
    }

    pub(crate) fn get<T: Data>(&self) -> Option<&T> {
        self.0
            .iter()
            .find_map(|(_, column)| column.as_ref()?.any().downcast_ref())
    }

    pub(crate) fn set<T: Data>(&mut self, value: T) {
        let (_, column) = self
            .0
            .iter_mut()
            .find(|(kind, _)| *kind == TypeId::of::<T>())
            .expect("declared controller column");
        *column = Some(Arc::new(value));
    }

    pub(crate) fn matches(&self, other: &Self) -> bool {
        self.0.len() == other.0.len()
            && self
                .0
                .iter()
                .zip(&other.0)
                .all(|((first, a), (second, b))| {
                    first == second
                        && match (a, b) {
                            (Some(a), Some(b)) => a.equals(b.as_ref()),
                            (None, None) => true,
                            _ => false,
                        }
                })
    }
}
