//! The projections an SDK query can bind and the membership that keeps its
//! ordered rows valid. The query owns the row cache and chooses how to visit it.
use super::touched::Journal;
use crate::{
    Component, Entity, Result,
    data::Stored,
    execution::params::{Context, ReadContext},
    rule::access::{Bindings, Projection},
};
use thrum_core::{
    Handle,
    sim::{ColumnRead, PublicationPage, WorldRead},
};

/// Data projected for one matching query row.
/// ```
/// use thrum::{Query, QueryData};
/// fn count<D: QueryData>(query: Query<'_, D>) -> u32 { query.count() }
/// ```
#[expect(private_bounds, reason = "only the SDK can define a query projection")]
pub trait QueryData: Data<Owned = Self::RowData> {
    /// Reusable data held for one matching row.
    /// ```
    /// use thrum::{Entity, QueryData};
    /// let _: <Entity as QueryData>::RowData = Default::default();
    /// ```
    type RowData: Default + Send + 'static;
    /// A shared view of one row.
    /// ```
    /// use thrum::{Entity, Query, QueryData};
    /// fn first<'a>(query: &'a Query<'_, Entity>) -> Option<<Entity as QueryData>::Read<'a>> {
    ///     query.iter().next()
    /// }
    /// ```
    type Read<'a>;
    /// A view with the access declared by the query.
    /// ```
    /// use thrum::{Component, Query, QueryData};
    /// #[derive(Component)] struct Health(u32);
    /// fn heal(mut query: Query<'_, &mut Health>) {
    ///     for health in &mut query {
    ///         let health: <&mut Health as QueryData>::Item<'_> = health;
    ///         health.0 += 1;
    ///     }
    /// }
    /// ```
    type Item<'a>;
    /// The same projection with references tied to the current rule.
    /// ```
    /// use thrum::{Component, Query, QueryData};
    /// #[derive(Component)] struct Health(u32);
    /// fn count<'a>(query: Query<'a, <&'static Health as QueryData>::For<'a>>) -> u32 {
    ///     query.count()
    /// }
    /// ```
    type For<'a>: QueryData<RowData = Self::RowData>;
}

/// A component presence filter.
/// ```
/// use thrum::{Component, Entity, Filter, Query, With};
/// #[derive(Component)] struct Player;
/// fn count<F: Filter>(query: Query<'_, Entity, F>) -> u32 { query.count() }
/// fn players(query: Query<'_, Entity, With<Player>>) -> u32 { count(query) }
/// ```
#[expect(private_bounds, reason = "only the SDK can define a query filter")]
pub trait Filter: Select {}

pub(crate) trait Data: Sized {
    const WRITES: bool;
    type Owned: Default + Send + 'static;
    type Presence<'a>;
    type Columns: Sync;

    fn describe(projection: &mut Projection);
    fn presence<'a>(world: &'a WorldRead<'_>, bindings: &'a Bindings) -> Self::Presence<'a>;
    fn matches(presence: &Self::Presence<'_>, slot: u32) -> bool;
    /// Count the components whose membership decides a match. A query keeps its rows until one
    /// of these counts changes, so a match that hangs on anything else needs another way to say so.
    fn members<'a>(presence: &'a Self::Presence<'_>, members: &mut Members<'a>);
    fn bind(context: &ReadContext<'_>) -> Self::Columns;
    fn read<'a>(
        columns: &Self::Columns,
        entity: Entity,
        physical: usize,
        data: &'a Self::Owned,
    ) -> <Self as QueryData>::Read<'a>
    where
        Self: QueryData;
    fn item<'a>(
        columns: &Self::Columns,
        entity: Entity,
        physical: usize,
        data: &'a mut Self::Owned,
    ) -> <Self as QueryData>::Item<'a>
    where
        Self: QueryData;
    fn journal<R>(
        _: &mut Journal<'_, Row<R>>,
        _: impl Fn(&mut R) -> &mut Self::Owned,
        _: &mut Context<'_, '_>,
    ) -> Result;
}

pub(crate) trait Select {
    const VISIBILITY: Option<u8> = None;
    type Columns<'a>;
    fn describe(projection: &mut Projection);
    fn bind<'a>(world: &'a WorldRead<'_>, bindings: &'a Bindings) -> Self::Columns<'a>;
    fn matches(columns: &Self::Columns<'_>, slot: u32) -> bool;
    /// As [`Data::members`].
    fn members<'a>(columns: &'a Self::Columns<'_>, members: &mut Members<'a>);
    type Published;
    fn bind_published(page: &PublicationPage) -> Self::Published;
    fn published(_: &Self::Published, _: usize) -> bool {
        true
    }
}

pub(crate) struct Row<T> {
    pub(super) entity: Entity,
    pub(super) handle: Handle,
    pub(super) physical: usize,
    pub(super) data: T,
}

/// The components whose membership decides a query's rows.
#[derive(Default)]
pub(crate) struct Members<'a> {
    changes: u64,
    /// The required component that the fewest entities have.
    fewest: Option<(usize, &'a dyn Slots)>,
}

impl<'a> Members<'a> {
    /// A projection with no required component can gain or lose a match
    /// on any birth or retirement, even if its own columns were untouched.
    pub(super) fn revision(&self, world: &WorldRead<'_>) -> u64 {
        match self.fewest {
            Some(_) => self.changes,
            None => self.changes + world.lives(),
        }
    }

    pub(super) fn fewest(&self) -> Option<(usize, &'a dyn Slots)> {
        self.fewest
    }
    pub(super) fn count<T: Component>(
        &mut self,
        column: &'a ColumnRead<'_, Stored<T>>,
        required: bool,
    ) {
        self.changes += column.members();
        let held = column.held();
        if required && self.fewest.is_none_or(|(fewest, _)| held < fewest) {
            self.fewest = Some((held, column));
        }
    }
}

/// The slots of the entities that have a component.
pub(super) trait Slots {
    fn visit(&self, visit: &mut dyn FnMut(u32));
}

impl<T: Component> Slots for ColumnRead<'_, Stored<T>> {
    fn visit(&self, visit: &mut dyn FnMut(u32)) {
        self.slots().for_each(visit);
    }
}
