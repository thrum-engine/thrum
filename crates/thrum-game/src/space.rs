use std::{
    cell::RefCell,
    sync::{Arc, Mutex},
};

use thrum_core::{
    Handle,
    profile::Vector,
    sim::{ColumnRead, WorldRead},
};
use thrum_sim2d::Circle;

use crate::{
    Angle, Entity, Error, Num, Result, Transform2d, Transform3d, Vec2,
    data::Stored,
    entity::family::{Climb, Tree},
    rule::{
        access::{Bindings, Parameter},
        looked::Looked,
        params::{Context, Param, ParameterList, ReadContext, ReadOnly},
    },
    runtime::Requests,
    transform::Transform,
    vec2,
};

#[derive(Clone, Copy, Debug, PartialEq)]
struct Body {
    entity: Entity,
    centre: Vec2,
    position: Vec2,
    parent_turn: Angle,
    parent_scale: Num,
    collider: Collider2d,
}

impl Body {
    fn world_path_point(self, local: Vec2) -> Vec2 {
        self.centre
            + self
                .parent_turn
                .rotate((local - self.position) * self.parent_scale)
    }

    fn circle(self, slot: u32) -> Circle {
        let radius = match self.collider.geometry.queried() {
            Geometry::Circle(radius) => radius,
            Geometry::Rect(half) => half.length().max(half.x.abs()).max(half.y.abs()),
            Geometry::Capsule(radius, half) => radius + half,
            Geometry::Polygon(..) => unreachable!("a queried polygon is its bounding circle"),
        };
        Circle {
            slot,
            centre: planar(self.centre),
            radius: radius.0,
        }
    }
}

pub(crate) fn planar(point: Vec2) -> Vector {
    Vector {
        x: point.x.0,
        y: point.y.0,
    }
}

pub(crate) fn from_planar(point: Vector) -> Vec2 {
    vec2(Num(point.x), Num(point.y))
}

#[derive(Default)]
pub(crate) struct SpaceRows {
    motion: Arc<MotionRows>,
    current: Arc<Standing>,
    paths: Arc<Paths>,
    /// A tick began, and `current` has not been told.
    began: bool,
}

/// What stood where when the tick began, or when it was born in the tick.
#[derive(Clone, Default)]
struct MotionRows {
    start: Arc<Standing>,
    births: Vec<Body>,
    level: Arc<crate::level::Built>,
}

impl MotionRows {
    fn born(&self, entity: Entity) -> Option<Body> {
        self.births
            .binary_search_by_key(&entity, |body| body.entity)
            .ok()
            .map(|index| self.births[index])
    }

    /// Where the entity in a slot began the tick.
    fn began(&self, slot: u32, entity: Entity) -> Option<Body> {
        self.start
            .at(slot)
            .filter(|body| body.entity == entity)
            .copied()
            .or_else(|| self.born(entity))
    }

    fn start_of(&self, entity: Entity) -> Option<Body> {
        self.start.body(entity).or_else(|| self.born(entity))
    }
}

fn reuse<T: Default>(storage: &mut Arc<T>) -> &mut T {
    if Arc::get_mut(storage).is_none() {
        *storage = Arc::default();
    }
    Arc::get_mut(storage).expect("space owns its snapshot")
}

impl Tracked<Vec2> for SpaceRows {
    fn start_position(&self, entity: Entity) -> Option<Vec2> {
        self.motion.start_of(entity).map(|body| body.position)
    }

    fn paths(&mut self) -> &mut Arc<Paths> {
        &mut self.paths
    }
}

impl SpaceRows {
    pub(crate) fn cuts(&self, output: &mut Vec<Entity>) {
        output.extend(
            self.paths
                .iter()
                .filter_map(|(entity, trace)| trace.cut.then_some(*entity)),
        );
    }

    pub(crate) fn end_motion(&mut self) {
        if !self.paths.is_empty() {
            Arc::make_mut(&mut self.paths).clear();
        }
    }

    pub(crate) fn builds(&self) -> u64 {
        self.current.builds
    }

    pub(crate) fn layer_builds(&self, layer: Layer) -> u64 {
        self.current
            .layers
            .get(&layer)
            .map_or(0, |rows| rows.builds)
    }

    pub(crate) fn begin(
        &mut self,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        tree: &Tree,
        cell: CellSize,
        level: &Arc<crate::level::Built>,
    ) {
        let motion = Arc::make_mut(&mut self.motion);
        reuse(&mut motion.start).update(world, bindings, tree, cell, |_, _| None);
        motion.births.clear();
        motion.level.clone_from(level);
        self.began = true;
    }

    pub(crate) fn newborn(
        &mut self,
        world: &WorldRead<'_>,
        bindings: &Bindings,
        entity: Entity,
        handle: Handle,
        tree: &Tree,
    ) {
        if let Some(body) = SpaceColumns::new(world, bindings, tree).body(entity, handle) {
            let births = &mut Arc::make_mut(&mut self.motion).births;
            let index = births.partition_point(|row| row.entity < entity);
            if births.get(index).is_none_or(|row| row.entity != entity) {
                births.insert(index, body);
            }
        }
    }

    fn update(&mut self, context: &ReadContext<'_>) -> Result {
        let cell = context
            .candidate
            .state
            .environment
            .space_cell
            .unwrap_or_default();
        let world = context.world.expect("space snapshot before rule loans");
        debug_assert!(context.candidate.lists_world(world));
        let tree = &context.candidate.state.hierarchy.tree;
        if self.began || !self.current.current(world, context.bindings, tree, cell) {
            let current = reuse(&mut self.current);
            if std::mem::take(&mut self.began) {
                current.rest();
            }
            let motion = &self.motion;
            current.update(world, context.bindings, tree, cell, |slot, entity| {
                motion.began(slot, entity)
            });
        }
        self.current.check()
    }
}

struct SpaceColumns<'t> {
    world: &'t WorldRead<'t>,
    tree: &'t Tree,
    colliders: ColumnRead<'t, Stored<Collider2d>>,
    two: ColumnRead<'t, Stored<Transform2d>>,
    three: ColumnRead<'t, Stored<Transform3d>>,
    /// Where what colliders are attached to stands, each worked out once.
    worlds: RefCell<(Climb<Transform2d>, Climb<Transform3d>)>,
}

impl<'t> SpaceColumns<'t> {
    fn new(world: &'t WorldRead<'_>, bindings: &Bindings, tree: &'t Tree) -> Self {
        Self {
            world,
            tree,
            colliders: world
                .column(bindings.read())
                .expect("declared collider read"),
            two: world
                .column(bindings.read())
                .expect("declared 2D transform read"),
            three: world
                .column(bindings.read())
                .expect("declared 3D transform read"),
            worlds: RefCell::default(),
        }
    }

    fn body(&self, entity: Entity, handle: Handle) -> Option<Body> {
        let mut collider = self.colliders.at_slot(handle.slot)?.0;
        if self.tree.is_disabled(entity) {
            return None;
        }
        let offset = collider.offset;
        let parent = self.tree.parent(entity);
        let mut parent_turn = Angle::ZERO;
        let mut parent_scale = Num::ONE;
        let (position, centre, scale) = if let Some(local) = self.two.at_slot(handle.slot) {
            let at = if let Some(parent) = parent {
                let worlds = &mut self.worlds.borrow_mut().0;
                let parent = worlds.world(self.tree, parent, |entity| {
                    self.two
                        .at_slot(self.world.handle(entity.stable())?.slot)
                        .map(|stored| stored.0)
                });
                parent_turn = parent.turn;
                parent_scale = parent.scale;
                parent.compose(local.0)
            } else {
                local.0
            };
            (
                local.0.position,
                at.position + at.turn.rotate(offset * at.scale),
                at.scale,
            )
        } else if let Some(local) = self.three.at_slot(handle.slot) {
            let at = if parent.is_some() {
                let worlds = &mut self.worlds.borrow_mut().1;
                worlds.world(self.tree, entity, |entity| {
                    self.three
                        .at_slot(self.world.handle(entity.stable())?.slot)
                        .map(|stored| stored.0)
                })
            } else {
                local.0
            };
            (
                vec2(local.0.position.x, local.0.position.z),
                vec2(at.position.x, at.position.z) + collider.shift_on(at),
                at.scale,
            )
        } else {
            (Vec2::ZERO, offset, Num::ONE)
        };
        collider.geometry = collider.geometry.scaled(scale);
        Some(Body {
            entity,
            centre,
            position,
            parent_turn,
            parent_scale,
            collider,
        })
    }
}

pub(crate) fn spatial_error(error: thrum_sim2d::QueryError) -> Error {
    Error::refused(
        "T0310",
        "Space2d",
        format!("invalid collision geometry: {error}"),
        "Use finite positions and nonnegative sizes within the collision domain.",
    )
}

fn collider_error(entity: Entity) -> Error {
    Error::refused(
        "T0310",
        format!("Collider2d of entity {entity}"),
        "its place or its size is outside what Space2d covers",
        "Use finite numbers up to 16,777,216 units, and no negative size.",
    )
}

#[doc(hidden)]
/// ```
/// use thrum::prelude::*;
/// use thrum::__derive::Param;
/// let _scratch = <Space2d as Param>::State::default();
/// ```
pub struct SpaceLoan {
    current: Arc<Standing>,
    motion: Arc<MotionRows>,
    paths: Arc<Paths>,
    /// How far any path that this tick recorded goes from where its collider now stands.
    excursion: std::sync::OnceLock<Num>,
    tick_dt: Num,
    level: Arc<crate::level::Built>,
    level_count: usize,
    requests: Option<Arc<Mutex<Requests>>>,
    /// The colliders that queries looked at.
    looked: Looked,
}

/// Read-only spatial queries at a rule's entry.
#[derive(Clone, Copy)]
/// ```
/// use thrum::prelude::*;
/// fn nearby(space: Space2d) -> usize { space.within(Vec2::ZERO, 8).count() }
/// ```
pub struct Space2d<'t> {
    view: &'t SpaceLoan,
    at_start: bool,
}

impl Space2d<'_> {
    /// Use this grid cell size for a scene.
    /// ```
    /// use thrum::prelude::*;
    /// Scene::<()>::default().space2d(Space2d::cells(4));
    /// ```
    pub fn cells(size: impl Into<Num>) -> CellSize {
        CellSize(size.into())
    }

    /// Query colliders as they stood when the tick began.
    #[must_use]
    /// ```
    /// use thrum::prelude::*;
    /// fn near_before_move(space: Space2d) -> bool { space.at_tick_start().within(Vec2::ZERO, 2).any() }
    /// ```
    pub const fn at_tick_start(self) -> Self {
        Self {
            view: self.view,
            at_start: true,
        }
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
        let mut rows = context
            .candidate
            .derived
            .space
            .lock()
            .expect("rule-entry space");
        rows.update(context)?;
        state.current.clone_from(&rows.current);
        state.motion.clone_from(&rows.motion);
        state.paths.clone_from(&rows.paths);
        state.tick_dt = context.tick.dt();
        state
            .level
            .clone_from(&context.candidate.state.environment.level_built.0);
        state.level_count = context.candidate.state.environment.level.count();
        state.requests = Some(Arc::clone(&context.candidate.requests));
        Ok(())
    }

    fn item<'t>(state: &'t mut Self::State, _: &ReadContext<'_>) -> Self::Item<'t> {
        Space2d {
            view: state,
            at_start: false,
        }
    }

    fn journal(state: &mut Self::State, context: &mut Context<'_, '_>) -> Result {
        state.looked.tell(context);
        // Leave the reusable snapshots in the shared store when the rule ends.
        state.current = Arc::clone(&EMPTY_SNAPSHOT);
        state.motion = Arc::clone(&EMPTY_MOTION);
        state.paths = Arc::clone(&EMPTY_PATHS);
        state.level = Arc::clone(&crate::level::EMPTY_LEVEL);
        state.requests = None;
        Ok(())
    }
}

static EMPTY_PATHS: std::sync::LazyLock<Arc<Paths>> = std::sync::LazyLock::new(Arc::default);
static EMPTY_MOTION: std::sync::LazyLock<Arc<MotionRows>> = std::sync::LazyLock::new(Arc::default);
static EMPTY_SNAPSHOT: std::sync::LazyLock<Arc<Standing>> = std::sync::LazyLock::new(Arc::default);

impl Default for SpaceLoan {
    fn default() -> Self {
        Self {
            current: Arc::clone(&EMPTY_SNAPSHOT),
            motion: Arc::clone(&EMPTY_MOTION),
            paths: Arc::clone(&EMPTY_PATHS),
            excursion: std::sync::OnceLock::new(),
            tick_dt: Num::ZERO,
            level: Arc::clone(&crate::level::EMPTY_LEVEL),
            level_count: 0,
            requests: None,
            looked: Looked::default(),
        }
    }
}

impl ReadOnly for Space2d<'_> {}

mod layer;
pub use layer::Layer;
mod collider;
pub(crate) use collider::Geometry;
pub use collider::{CellSize, Collider2d};
mod movement;
mod standing;
use standing::Standing;
pub(crate) mod path;
pub(crate) mod trajectory;
pub use movement::{Move2d, Moved2d, Side};
use trajectory::{Paths, Tracked};
mod query;
pub(crate) use query::{BodyPath, Filter};
pub use query::{Found, Hit, Layers, Motion, Near, Swept};

#[cfg(test)]
mod tests {
    impl super::SpaceRows {
        pub(crate) fn path_count(&self) -> usize {
            self.paths.len()
        }
    }
}
