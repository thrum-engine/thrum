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

use crate::{Num, Transform2d, Transform3d, Vec2, Vec3};

/// Where a mark goes: a [`Vec2`] or a [`Vec3`], a `[f32; 2]` or a `[f32; 3]`, or a transform. In a 3D game a
/// place with two numbers lies on the ground, as a [`Collider2d`](crate::Collider2d) does.
/// ```
/// use thrum::{sketch::Place, vec2, vec3};
/// let _on_the_ground: Place = vec2(3, 4).into();
/// let _above_it: Place = vec3(3, 1, 4).into();
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Place(pub(crate) Spot);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Spot {
    Flat([f32; 2]),
    Deep([f32; 3]),
}

impl From<[f32; 2]> for Place {
    fn from(at: [f32; 2]) -> Self {
        Self(Spot::Flat(at))
    }
}

impl From<[f32; 3]> for Place {
    fn from(at: [f32; 3]) -> Self {
        Self(Spot::Deep(at))
    }
}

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
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Form {
    Point,
    Line(Place),
    Ball(f32),
    /// The whole size of a box that stands square to the world.
    Area(Place),
}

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
    crate::dev::seen::sketched(|| (at.into(), form(), name.to_string()));
}
