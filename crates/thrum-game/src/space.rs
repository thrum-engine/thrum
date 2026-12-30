use std::sync::{Arc, OnceLock};

use thrum_core::{Handle, sim::WorldTxn};

use self::{fixed::Collision, requests::Refuse, store::ReadRows};
use crate::{Entity, Num, Result};

#[doc(hidden)]
/// ```
/// use thrum::prelude::*;
/// use thrum::__derive::Param;
/// let _scratch = <Space2d as Param>::State::default();
/// ```
#[derive(Default)]
pub struct SpaceLoan(Option<Loan>);

impl SpaceLoan {
    pub(crate) fn read(
        store: &mut SpaceRows,
        input: Input<'_>,
        subset: Option<&[(Entity, Handle)]>,
        cell: CellSize,
        level: Collision,
        tick_dt: Num,
        requests: Arc<dyn Refuse>,
    ) -> Result<Self> {
        let rows = store.read(input, cell, subset)?;
        Ok(Self(Some(Loan {
            rows,
            level,
            tick_dt,
            requests,
            excursion: OnceLock::new(),
            looked: Looked::default(),
        })))
    }

    pub(crate) fn view(&self) -> Space2d<'_> {
        Space2d {
            view: self.0.as_ref().expect("prepared 2D space loan"),
            at_start: false,
        }
    }

    pub(crate) fn journal(&mut self, world: Option<&WorldTxn<'_>>) {
        if let Some(mut loan) = self.0.take() {
            loan.looked.tell(world);
        }
    }
}

struct Loan {
    rows: ReadRows,
    /// How far any path that this tick recorded goes from where its collider now stands.
    excursion: OnceLock<Num>,
    tick_dt: Num,
    level: Collision,
    requests: Arc<dyn Refuse>,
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
    view: &'t Loan,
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

pub(crate) mod looked;
use looked::Looked;
mod layer;
pub(crate) mod material;
pub use layer::Layer;
mod collider;
pub(crate) use collider::Geometry;
pub use collider::{CellSize, Collider2d};
mod filter;
pub(crate) mod fixed;
#[cfg(not(thrum_flat))]
pub(crate) use filter::Filter;
pub use filter::Layers;
mod coordinates;
pub(crate) use coordinates::{from_planar, planar};
mod casting;
pub(crate) use casting::BodyPath;
pub(crate) mod movement;
mod rows;
mod standing;
pub(crate) use rows::Input;
mod store;
pub(crate) use store::SpaceRows;
pub(crate) mod path;
pub(crate) mod query;
pub(crate) mod requests;
pub(crate) mod trajectory;
