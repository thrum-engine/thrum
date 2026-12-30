//! Rigid bodies in 2D: circles, boxes, capsules and convex polygons that fall, bounce,
//! slide, roll, rest and sleep.
//!
//! [`BodyStep::step`] advances every body one tick with a soft-constraint solver after
//! Box2D 3's soft step, whose notice is `BOX2D-LICENSE` in this package. Every operation on
//! a body's state is the profile's, so the step gives one result on every device. A body's
//! turn is a unit pair, a [`Rotation`], advanced by multiplication and renormalised with a
//! square root: the step calls no sine or cosine.
//!
//! A body is world state, registered by the game as a component. A touching pair's
//! contact points and impulses are world state too, held in [`Contacts`], which the game
//! keeps in its authority resources so that the digest, the undo journal and a baseline
//! cover it. The index the step builds is derived and is rebuilt every tick. [`FixedBodies`] keeps
//! a level's static bodies, so that a step pays only for those near a body that moves.
//!
//! The constants assume units near a metre: a contact is allowed 0.005 units of overlap,
//! and the solver pushes an overlap apart at no more than 3 units a second.
mod collide;
mod contacts;
mod fixed;
mod floor;
mod math;
mod shape;
mod solver;
mod state;
mod step;

pub use contacts::{ContactEvent, ContactEventKind, Contacts};
pub use fixed::FixedBodies;
pub use math::Rotation;
pub use shape::{BodyShape, MAX_POLYGON_POINTS, Polygon, ShapeError};
pub use solver::StepStats;
pub use state::{Body, BodyEntry, BodyKind, Settings};
pub use step::{BodyStep, StepError};
