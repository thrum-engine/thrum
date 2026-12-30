//! Marks that a rule or a frame function draws for whoever makes the game: the line a guard aims along, the
//! ring in which he hears, the place a drone means to reach.
//!
//! They show where the game's solid things do, on the tools page under **Solid things** and in a picture that an
//! agent asks for with `show` of `["solid"]`. A mark of a rule stands for the tick that drew it, and one of a
//! frame function for its picture. None of it is part of the world, and a finished game draws nothing.
//!
//! ```
//! use thrum::prelude::*;
//! #[derive(Component)] struct Guard { hears: Num }
//! fn listen(guards: Query<(&Transform3d, &Guard)>) {
//!     for (at, guard) in &guards {
//!         sketch::ball(at.position, guard.hears, "hears");
//!     }
//! }
//! ```

use std::fmt::Display;

pub(crate) use crate::observation::Form;
pub use crate::observation::Place;
#[cfg(feature = "dev")]
pub(crate) use crate::observation::Spot;
use crate::{Num, Transform2d, Transform3d, Vec2, Vec3};

impl From<Vec2> for Place {
    fn from(at: Vec2) -> Self {
        [at.x.float(), at.y.float()].into()
    }
}

impl From<Vec3> for Place {
    fn from(at: Vec3) -> Self {
        at.f32().into()
    }
}

impl From<Transform2d> for Place {
    fn from(at: Transform2d) -> Self {
        at.position.into()
    }
}

impl From<Transform3d> for Place {
    fn from(at: Transform3d) -> Self {
        at.position.into()
    }
}

/// What a mark looks like.
/// Mark a place.
/// ```
/// use thrum::prelude::*;
/// #[derive(Component)] struct Drone { goal: Vec3 }
/// fn fly(drones: Query<(Entity, &Drone)>) {
///     for (who, drone) in &drones {
///         sketch::point(drone.goal, format_args!("goal of {who}"));
///     }
/// }
/// ```
#[inline]
#[cfg_attr(feature = "dev", track_caller)]
pub fn point(at: impl Into<Place>, name: impl Display) {
    draw(at, name, || Form::Point);
}

/// Draw a line from one place to another.
/// ```
/// use thrum::prelude::*;
/// fn aim(eye: Vec2, target: Vec2) { sketch::line(eye, target, "aims"); }
/// ```
#[inline]
#[cfg_attr(feature = "dev", track_caller)]
pub fn line(from: impl Into<Place>, to: impl Into<Place>, name: impl Display) {
    draw(from, name, || Form::Line(to.into()));
}

/// Draw a circle about a place, and a sphere in a 3D game.
/// ```
/// use thrum::prelude::*;
/// fn alarm(bell: Vec2) { sketch::ball(bell, 6, "wakes everybody"); }
/// ```
#[inline]
#[cfg_attr(feature = "dev", track_caller)]
pub fn ball(at: impl Into<Place>, radius: impl Into<Num>, name: impl Display) {
    draw(at, name, || Form::Ball(radius.into().float()));
}

/// Draw a box of this size about its middle, square to the world.
/// ```
/// use thrum::prelude::*;
/// fn goal(at: Vec2) { sketch::area(at, vec2(2, 1), "goal"); }
/// fn hall(at: Vec3) { sketch::area(at, vec3(8, 3, 12), "hall"); }
/// ```
#[inline]
#[cfg_attr(feature = "dev", track_caller)]
pub fn area(middle: impl Into<Place>, size: impl Into<Place>, name: impl Display) {
    draw(middle, name, || Form::Area(size.into()));
}

#[inline]
#[cfg_attr(feature = "dev", track_caller)]
#[cfg_attr(
    not(feature = "dev"),
    expect(
        unused_variables,
        clippy::needless_pass_by_value,
        reason = "a finished game draws no marks"
    )
)]
fn draw(at: impl Into<Place>, name: impl Display, form: impl FnOnce() -> Form) {
    #[cfg(feature = "dev")]
    crate::fault::seen::sketched(|| (at.into(), form(), name.to_string()));
}
