//! An internal part of [Thrum](https://github.com/thrum-engine/thrum), not a standalone API.
//!
//! Reusable derived circle grid. Query order is cell row, column, then slot.
//! [`bodies`] steps 2D rigid bodies over the same grid.
pub mod bodies;
mod fixed;
mod grid;
mod shape;
mod sweep;

pub use fixed::FixedCollision;
pub use grid::{CircleIndex, moving::MovingCircles};
pub use shape::{Circle, QueryError, Shape};
pub use sweep::{
    CONTACT_TOLERANCE, CircleContact, CircleMotion, sweep_axis_face, sweep_box_segment,
    sweep_circle_shape, sweep_circles,
};

#[doc(hidden)]
pub const SIMULATION_BUILD: &str = env!("THRUM_SIMULATION_BUILD");
