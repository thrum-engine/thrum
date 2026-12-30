//! A rule reads the family and transforms at its entry boundary.
use crate::{
    Entity, Error, Part, Result, Transform2d, Transform3d,
    entity::family::Tree,
    ids::LiveDirectory,
    rule::params::{Param, ParameterList, ReadContext, ReadOnly},
    runtime::Requests,
};
use std::sync::{Arc, Mutex};
use thrum_core::sim::{RuleColumn, RuleRows};
static EMPTY_TREE: std::sync::LazyLock<Arc<Tree>> = std::sync::LazyLock::new(Arc::default);

#[doc(hidden)]
/// ```
/// use thrum::{Family, __derive::Param};
/// let _ = <Family<'static> as Param>::State::default();
/// ```
pub struct FamilyRows {
    pub(super) tree: Arc<Tree>,
    live: Option<LiveDirectory>,
    requests: Arc<Mutex<Requests>>,
}

impl Default for FamilyRows {
    fn default() -> Self {
        Self {
            tree: Arc::clone(&EMPTY_TREE),
            live: None,
            requests: Arc::default(),
        }
    }
}

impl FamilyRows {
    pub(super) fn bind(&mut self, context: &ReadContext<'_>) {
        self.bind_candidate(context.candidate, context.entities);
    }

    pub(super) fn bind_candidate(
        &mut self,
        candidate: &crate::runtime::Candidate,
        entities: &LiveDirectory,
    ) {
        self.tree.clone_from(&candidate.state.hierarchy.tree);
        self.requests.clone_from(&candidate.requests);
        self.live = Some(Arc::clone(entities));
    }

    pub(super) fn release_tree(&mut self) {
        self.tree = Arc::clone(&EMPTY_TREE);
    }

    pub(super) fn release_directory(&mut self) {
        self.live = None;
    }

    pub(super) fn len(&self) -> usize {
        self.live.as_ref().map_or(0, |live| live.len())
    }

    fn slot(&self, entity: Entity) -> Option<u32> {
        let live = self.live.as_ref()?;
        let index = live.binary_search_by_key(&entity, |row| row.0).ok()?;
        Some(live[index].1.slot)
    }

    pub(super) fn alive(&self, entity: Entity) -> bool {
        self.slot(entity).is_some()
    }

    pub(super) fn part(&self, parent: Entity, part: Part) -> Entity {
        if let Some(entity) = self.tree.part(parent, part) {
            return entity;
        }
        self.refuse(|| {
            Error::refused(
                "T0309",
                format!("part {part:?} of {parent:?}"),
                "the entity has no such part",
                "Define the part with PrefabDef::part or use a part the prefab declares.",
            )
        });
        parent
    }

    /// Refuse the tick for a question about the place of something that has none.
    fn expect_alive(&self, entity: Entity) {
        if !self.alive(entity) {
            self.refuse(|| {
                Error::refused(
                    "T0313",
                    format!("the place of {entity:?}"),
                    "it was not in the world when the rule began",
                    "Ask alive(..) first. The rule that spawns something can ask its own Entities where it is, not its Family.",
                )
            });
        }
    }

    fn refuse(&self, error: impl FnOnce() -> Error) {
        self.requests
            .lock()
            .expect("rule requests")
            .error
            .get_or_insert_with(error);
    }
}

#[expect(unsafe_code, reason = "read the immutable rule-entry transform column")]
fn entry<T: Copy>(column: &RuleColumn<crate::data::Stored<T>>, row: usize) -> Option<T> {
    // SAFETY: The row is from this callback's live directory. Query writes are
    // held in projection scratch until the callback releases its loans.
    unsafe { column.read(row) }.map(|stored| stored.0)
}

pub(super) struct FamilyTransforms {
    rows: RuleRows,
    two: RuleColumn<crate::data::Stored<Transform2d>>,
    three: RuleColumn<crate::data::Stored<Transform3d>>,
}

impl FamilyTransforms {
    pub(super) fn bind(context: &ReadContext<'_>) -> Self {
        let loans = context.loans.expect("lending family transforms");
        Self {
            rows: loans.rows.expect("lending family row directory"),
            two: loans.column(),
            three: loans.column(),
        }
    }

    fn own2d(&self, rows: &FamilyRows, entity: Entity) -> Option<Transform2d> {
        entry(&self.two, self.physical(rows, entity)?)
    }

    fn own3d(&self, rows: &FamilyRows, entity: Entity) -> Option<Transform3d> {
        entry(&self.three, self.physical(rows, entity)?)
    }

    pub(super) fn world2d(&self, rows: &FamilyRows, entity: Entity) -> Transform2d {
        rows.expect_alive(entity);
        rows.tree.world(entity, |entity| self.own2d(rows, entity))
    }

    pub(super) fn world3d(&self, rows: &FamilyRows, entity: Entity) -> Transform3d {
        rows.expect_alive(entity);
        rows.tree.world(entity, |entity| self.own3d(rows, entity))
    }

    #[expect(
        unsafe_code,
        reason = "resolve live slots in the rule's fixed directory"
    )]
    fn physical(&self, family: &FamilyRows, entity: Entity) -> Option<usize> {
        let slot = family.slot(entity)?;
        // SAFETY: The family and directory come from the same live callback.
        Some(unsafe { self.rows.physical_row(slot) })
    }
}

/// Read the hierarchy and transforms as they stood when the rule began.
/// ```
/// use thrum::prelude::*;
/// fn living(family: Family, entity: Entity) -> bool { family.alive(entity) }
/// ```
pub struct Family<'a>(&'a FamilyRows, FamilyTransforms);

impl Family<'_> {
    /// Whether the entity was alive when the rule began.
    /// ```
    /// use thrum::prelude::*;
    /// fn living(family: Family, entity: Entity) -> bool { family.alive(entity) }
    /// ```
    pub fn alive(&self, entity: Entity) -> bool {
        self.0.alive(entity)
    }

    /// The entity's parent, if attached.
    /// ```
    /// use thrum::prelude::*;
    /// fn is_root(family: Family, entity: Entity) -> bool { family.parent(entity).is_none() }
    /// ```
    pub fn parent(&self, child: Entity) -> Option<Entity> {
        self.0.tree.parent(child)
    }

    /// The direct children of this parent, in attachment order.
    /// ```
    /// use thrum::prelude::*;
    /// fn first(family: Family, root: Entity) -> Option<Entity> { family.children(root).next() }
    /// ```
    pub fn children(&self, parent: Entity) -> impl ExactSizeIterator<Item = Entity> + use<> {
        self.0.tree.child_iter(parent)
    }

    /// Find a named child. A missing part refuses the tick.
    ///
    /// # Panics
    /// Only if the rule's request lock is poisoned.
    /// ```
    /// use thrum::prelude::*;
    /// fn socket(family: Family, root: Entity) -> Entity { family.part(root, Part::new("back")) }
    /// ```
    pub fn part(&self, parent: Entity, part: Part) -> Entity {
        self.0.part(parent, part)
    }

    /// Compose the 2D transform through its parents. An entity that is gone refuses the tick.
    /// ```
    /// use thrum::prelude::*;
    /// fn place(family: Family, entity: Entity) -> Vec2 { family.world2d(entity).position }
    /// ```
    pub fn world2d(&self, entity: Entity) -> Transform2d {
        self.1.world2d(self.0, entity)
    }

    /// What is attached to what.
    pub(crate) fn tree(&self) -> &Tree {
        &self.0.tree
    }

    /// An entity's own 2D transform when the rule began, which is relative to its parent.
    pub(crate) fn own2d(&self, entity: Entity) -> Option<Transform2d> {
        self.1.own2d(self.0, entity)
    }

    /// As [`own2d`](Self::own2d), in 3D.
    pub(crate) fn own3d(&self, entity: Entity) -> Option<Transform3d> {
        self.1.own3d(self.0, entity)
    }

    /// Compose the 3D transform through its parents. An entity that is gone refuses the tick.
    /// ```
    /// use thrum::prelude::*;
    /// fn place(family: Family, entity: Entity) -> Vec3 { family.world3d(entity).position }
    /// ```
    pub fn world3d(&self, entity: Entity) -> Transform3d {
        self.1.world3d(self.0, entity)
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

    fn journal(state: &mut Self::State, _: &mut crate::rule::params::Context<'_, '_>) -> Result {
        state.release_tree();
        state.release_directory();
        Ok(())
    }
}

impl ReadOnly for Family<'_> {}
