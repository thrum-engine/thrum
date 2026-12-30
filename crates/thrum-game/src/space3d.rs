use std::sync::Arc;

use thrum_core::Handle;

use crate::{Entity, Num, Result, space::requests::Refuse};

use self::{rows::Rows, store::ReadRows, sweeps::Sweeps};
pub(crate) use rows::Input;
pub(crate) use store::SpaceRows;

mod collider;
pub(crate) mod coordinates;
pub(crate) mod fixed;
mod geometry;
mod hull;
mod index;
pub(crate) mod movement;
pub(crate) mod query;
mod rows;
mod standing;
mod store;
mod sweeps;

pub use collider::Collider3d;
pub(crate) use collider::{MAX_PARTS, Part, Solid};
pub(crate) use coordinates::{from_point, point};
pub(crate) use geometry::{Contact, ball, finite, query_error, skin, walkable};

#[doc(hidden)]
/// ```
/// use thrum::prelude::*;
/// use thrum::__derive::Param;
/// let _scratch = <Space3d as Param>::State::default();
/// ```
#[derive(Default)]
pub struct Space3dLoan(Option<Loan>);

impl Space3dLoan {
    pub(crate) fn read(
        store: &mut SpaceRows,
        input: Input<'_>,
        subset: Option<&[(Entity, Handle)]>,
        level: fixed::Collision,
        tick_dt: Num,
        requests: Arc<dyn Refuse>,
    ) -> Result<Self> {
        let rows = store.read(input, subset)?;
        Ok(Self(Some(Loan {
            rows,
            level,
            tick_dt,
            requests,
            sweeps: Sweeps::default(),
        })))
    }

    pub(crate) fn view(&self) -> Space3d<'_> {
        Space3d {
            view: self.0.as_ref().expect("prepared 3D space loan"),
            at_start: false,
        }
    }
}

struct Loan {
    sweeps: Sweeps,
    rows: ReadRows,
    tick_dt: Num,
    level: fixed::Collision,
    requests: Arc<dyn Refuse>,
}

/// Read-only queries of the colliders in space and the 3D level, at a rule's entry.
#[derive(Clone, Copy)]
/// ```
/// use thrum::prelude::*;
/// const ENEMIES: Layer = Layer::new("enemies");
/// fn surrounded(space: Space3d, at: Vec3) -> bool { space.within(at, 4).on(ENEMIES).count() > 3 }
/// ```
pub struct Space3d<'t> {
    view: &'t Loan,
    at_start: bool,
}

impl Space3d<'_> {
    /// Query colliders as they stood when the tick began.
    #[must_use]
    /// ```
    /// use thrum::prelude::*;
    /// fn near_before_move(space: Space3d) -> bool { space.at_tick_start().within(Vec3::ZERO, 2).any() }
    /// ```
    pub const fn at_tick_start(self) -> Self {
        Self {
            view: self.view,
            at_start: true,
        }
    }

    fn rows(&self) -> &Rows {
        if self.at_start {
            self.view.rows.motion.start()
        } else {
            self.view.rows.current.rows()
        }
    }
}
