//! Planar vector helpers over the profile number. Every operation is one of the
//! profile's: add, subtract, multiply, divide and square root, each rounded once.
use thrum_core::profile::{Number as N, StateEncode, Vector};

pub(super) fn vector(x: N, y: N) -> Vector {
    Vector { x, y }
}
pub(super) fn add(a: Vector, b: Vector) -> Vector {
    vector(a.x + b.x, a.y + b.y)
}
pub(super) fn sub(a: Vector, b: Vector) -> Vector {
    vector(a.x - b.x, a.y - b.y)
}
pub(super) fn scale(a: Vector, s: N) -> Vector {
    vector(a.x * s, a.y * s)
}
pub(super) fn neg(a: Vector) -> Vector {
    vector(-a.x, -a.y)
}
pub(super) fn dot(a: Vector, b: Vector) -> N {
    a.x * b.x + a.y * b.y
}
/// The scalar cross product a × b.
pub(super) fn cross(a: Vector, b: Vector) -> N {
    a.x * b.y - a.y * b.x
}
/// The cross product of an angular speed with an offset, s × v.
pub(super) fn spin(s: N, v: Vector) -> Vector {
    vector(-(s * v.y), s * v.x)
}
pub(super) fn length(a: Vector) -> N {
    dot(a, a).sqrt()
}
pub(super) fn half() -> N {
    N::ONE / N::from_i32(2)
}

/// A body's turn as a unit pair: the cosine and sine of its angle.
#[derive(Clone, Copy, Debug, PartialEq)]
#[must_use]
pub struct Rotation {
    /// Cosine of the angle.
    pub cos: N,
    /// Sine of the angle.
    pub sin: N,
}

impl Default for Rotation {
    fn default() -> Self {
        Self::IDENTITY
    }
}

impl Rotation {
    /// No turn.
    pub const IDENTITY: Self = Self {
        cos: N::ONE,
        sin: N::ZERO,
    };

    /// The turn that takes the x axis to a direction, or `None` for a zero or invalid direction.
    pub fn from_direction(direction: Vector) -> Option<Self> {
        let size = length(direction);
        (size.is_finite() && size > N::ZERO).then(|| Self {
            cos: direction.x / size,
            sin: direction.y / size,
        })
    }
    /// Turn a vector by this rotation.
    pub fn rotate(self, v: Vector) -> Vector {
        vector(
            self.cos * v.x - self.sin * v.y,
            self.sin * v.x + self.cos * v.y,
        )
    }
    /// Turn a vector back by this rotation.
    pub fn unrotate(self, v: Vector) -> Vector {
        vector(
            self.cos * v.x + self.sin * v.y,
            self.cos * v.y - self.sin * v.x,
        )
    }
    /// This turn followed by `other`.
    pub fn then(self, other: Self) -> Self {
        Self {
            cos: other.cos * self.cos - other.sin * self.sin,
            sin: other.sin * self.cos + other.cos * self.sin,
        }
        .normalised()
    }
    /// Advance by a small angle in radians, renormalised with a square root.
    pub(crate) fn advance(self, angle: N) -> Self {
        Self {
            cos: self.cos - angle * self.sin,
            sin: self.sin + angle * self.cos,
        }
        .normalised()
    }
    fn normalised(self) -> Self {
        let size = (self.cos * self.cos + self.sin * self.sin).sqrt();
        if size > N::ZERO {
            Self {
                cos: self.cos / size,
                sin: self.sin / size,
            }
        } else {
            Self::IDENTITY
        }
    }
}
