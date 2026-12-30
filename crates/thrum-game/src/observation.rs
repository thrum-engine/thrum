//! A mark is a position and a shape. The optional recording of marks
//! and spatial queries lives only as long as a development connection.

#[cfg(feature = "dev")]
pub(crate) mod marks;
#[cfg(feature = "dev")]
pub(crate) mod profile;

/// Where a mark goes: a [`Vec2`](crate::Vec2) or a [`Vec3`](crate::Vec3), a `[f32; 2]` or a `[f32; 3]`, or a transform. In a 3D game a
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

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Form {
    Point,
    Line(Place),
    Ball(f32),
    /// The whole size of a box that stands square to the world.
    Area(Place),
}

#[cfg(feature = "dev")]
pub(crate) mod stopped;
