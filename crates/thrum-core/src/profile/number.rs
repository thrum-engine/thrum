//! The scalar arithmetic used in every portable rule and vector lane.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// Exactly rounded binary32 arithmetic for deterministic rules.
#[derive(Clone, Copy, Debug, Default, PartialEq, PartialOrd)]
#[repr(transparent)]
#[must_use]
pub struct Number(pub(super) f32);

impl Number {
    /// Zero.
    pub const ZERO: Self = Self(0.0);
    /// One.
    pub const ONE: Self = Self(1.0);

    /// Round an authored literal once to binary32.
    #[inline]
    pub const fn literal(value: f32) -> Self {
        Self(value)
    }

    /// Convert an integer with binary32 rounding.
    #[inline]
    pub fn from_i32(value: i32) -> Self {
        Self(value as f32)
    }
    /// Saturating integer conversion, with NaN mapped to zero.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "profile specifies Rust saturating conversion"
    )]
    #[inline]
    pub fn to_i32(self) -> i32 {
        self.0 as i32
    }
    /// Convert a device axis through the input wire's canonical quantization.
    #[expect(clippy::cast_possible_truncation, reason = "bounded wire quantization")]
    #[inline]
    pub fn from_axis(axis: f32) -> Self {
        let quantized = (f64::from(axis.clamp(-1.0, 1.0)) * 32767.0).round() as i16;
        Self(f32::from(quantized) / 32767.0)
    }
    /// Stored binary32 bits, including the sign of zero.
    #[inline]
    pub fn to_bits(self) -> u32 {
        self.0.to_bits()
    }
    /// Square root, rounded once.
    #[inline]
    pub fn sqrt(self) -> Self {
        Self(self.0.sqrt())
    }
    /// Absolute value.
    #[inline]
    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }
    /// Floor.
    #[inline]
    pub fn floor(self) -> Self {
        Self(self.0.floor())
    }
    /// Ceiling.
    #[inline]
    pub fn ceil(self) -> Self {
        Self(self.0.ceil())
    }
    /// Truncation toward zero.
    #[inline]
    pub fn trunc(self) -> Self {
        Self(self.0.trunc())
    }
    /// Round ties away from zero.
    #[inline]
    pub fn round(self) -> Self {
        Self(self.0.round())
    }
    /// Comparison-based minimum, choosing the right operand on equality.
    #[inline]
    pub fn min(self, other: Self) -> Self {
        if self < other { self } else { other }
    }
    /// Comparison-based maximum, choosing the right operand on equality.
    #[inline]
    pub fn max(self, other: Self) -> Self {
        if self > other { self } else { other }
    }
    /// Comparison-based clamp.
    #[inline]
    pub fn clamp(self, low: Self, high: Self) -> Self {
        self.max(low).min(high)
    }
}

macro_rules! arithmetic {
    ($trait:ident, $method:ident, $op:tt) => {
        impl $trait for Number {
            type Output = Self;
            #[inline]
            fn $method(self, rhs: Self) -> Self { Self(self.0 $op rhs.0) }
        }
    };
}
arithmetic!(Add, add, +);
arithmetic!(Sub, sub, -);
arithmetic!(Mul, mul, *);
arithmetic!(Div, div, /);
impl Neg for Number {
    type Output = Self;
    #[inline]
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

/// The products of every row with `by`, all added up and rounded once at the end, or `None` where
/// binary64 cannot tell which way that rounds. An exact sum gives the same bits, at many times the cost.
///
/// A product of two numbers fits a binary64, and so nearly does their sum: what its rounding may
/// have lost is worked out along with it. The sum is only given if it rounds alike at both ends of that.
#[inline]
pub fn sum_of_products<const WIDE: usize, const ROWS: usize>(
    by: [Number; WIDE],
    rows: [[Number; WIDE]; ROWS],
) -> Option<Number> {
    let by = by.map(|number| f64::from(number.0));
    let (mut sums, mut sizes) = ([0.0_f64; WIDE], [0.0_f64; WIDE]);
    for row in rows {
        for (at, number) in row.into_iter().enumerate() {
            let product = by[at] * f64::from(number.0);
            sums[at] += product;
            sizes[at] += product.abs();
        }
    }
    let sum = sums.into_iter().fold(0.0, |all, one| all + one);
    let size = sizes.into_iter().fold(0.0, |all, one| all + one);
    // Below this the least bits of a number are further apart than its size says.
    if sum.abs() < 1.0e-30 {
        return None;
    }
    // More than its additions may lose, and a hair for a sum that ends half way between two numbers.
    let lost = size * ((WIDE * ROWS) as f64 * f64::EPSILON) + sum.abs() * (f64::EPSILON * 4096.0);
    #[expect(clippy::cast_possible_truncation, reason = "this is the one rounding")]
    let (low, high) = ((sum - lost) as f32, (sum + lost) as f32);
    (low.to_bits() == high.to_bits()).then_some(Number(low))
}

/// Two profile numbers, in game-selected planar coordinates.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Vector {
    /// First coordinate.
    pub x: Number,
    /// Second coordinate.
    pub y: Number,
}
