//! Four numbers worked on side by side, each to the bit as it would be alone.
//!
//! ARM processors and WebAssembly have registers of four numbers, which `lanes/neon.rs` and
//! `lanes/wasm.rs` name. Elsewhere `lanes/plain.rs` has plain arrays, and the compiler finds what it
//! can. All three do the same operations, each rounded once. What differs between the four is chosen
//! with a [`Mask`], since they cannot branch apart.
#![expect(
    clippy::inline_always,
    reason = "a call between two of these would take them out of their registers"
)]

use std::{
    fmt,
    ops::{Add, BitAnd, BitOr, Div, Mul, Neg, Sub},
};

use super::Number;

#[cfg_attr(
    all(target_arch = "aarch64", target_feature = "neon"),
    path = "lanes/neon.rs"
)]
#[cfg_attr(
    all(target_arch = "wasm32", target_feature = "simd128"),
    path = "lanes/wasm.rs"
)]
#[cfg_attr(
    not(any(
        all(target_arch = "aarch64", target_feature = "neon"),
        all(target_arch = "wasm32", target_feature = "simd128")
    )),
    path = "lanes/plain.rs"
)]
mod register;

#[cfg(test)]
#[path = "lanes/plain.rs"]
mod plain;
#[cfg(test)]
#[path = "lanes/tests.rs"]
mod tests;

/// Four numbers.
#[derive(Clone, Copy)]
#[must_use]
pub struct Four(register::Lanes);

/// A yes or a no for each of four numbers.
#[derive(Clone, Copy)]
#[must_use]
pub struct Mask(register::Bits);

impl Four {
    /// Four zeros.
    pub const ZERO: Self = Self(register::ZERO);

    /// These four.
    #[inline(always)]
    pub fn new([a, b, c, d]: [Number; 4]) -> Self {
        Self(register::of([a.0, b.0, c.0, d.0]))
    }

    /// One number four times.
    #[inline(always)]
    pub fn all(number: Number) -> Self {
        Self(register::all(number.0))
    }

    /// The four apart again.
    #[inline(always)]
    pub fn parts(self) -> [Number; 4] {
        register::parts(self.0).map(Number)
    }

    /// The first of each, then the second of each, and so on. Twice gives back what was there.
    #[inline(always)]
    pub fn turned(four: [Self; 4]) -> [Self; 4] {
        register::turned(four.map(|one| one.0)).map(Self)
    }

    /// Square roots, each rounded once.
    #[inline(always)]
    pub fn sqrt(self) -> Self {
        Self(register::sqrt(self.0))
    }

    /// Each without its sign.
    #[inline(always)]
    pub fn abs(self) -> Self {
        Self(register::abs(self.0))
    }

    /// As [`Number::max`] of each two.
    #[inline(always)]
    pub fn max(self, other: Self) -> Self {
        self.above(other).pick(self, other)
    }

    /// Which are more than the other's.
    #[inline(always)]
    pub fn above(self, other: Self) -> Mask {
        Mask(register::above(self.0, other.0))
    }
}

impl Mask {
    /// These four answers.
    #[inline(always)]
    pub fn new(is: [bool; 4]) -> Self {
        Four::new(is.map(|yes| Number(f32::from(u8::from(yes))))).above(Four::ZERO)
    }

    /// Whether any is a yes.
    #[inline(always)]
    #[must_use]
    pub fn any(self) -> bool {
        register::any(self.0)
    }

    /// The first of each two where this says yes, and the second elsewhere.
    #[inline(always)]
    pub fn pick(self, yes: Four, no: Four) -> Four {
        Four(register::pick(self.0, yes.0, no.0))
    }
}

impl Default for Four {
    fn default() -> Self {
        Self::ZERO
    }
}

impl Default for Mask {
    fn default() -> Self {
        Self::new([false; 4])
    }
}

impl fmt::Debug for Four {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.parts().fmt(f)
    }
}

impl fmt::Debug for Mask {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.pick(Four::all(Number::ONE), Four::ZERO).fmt(f)
    }
}

macro_rules! operators {
    ($($kind:ident: $trait:ident, $method:ident;)*) => {$(
        impl $trait for $kind {
            type Output = Self;
            #[inline(always)]
            fn $method(self, other: Self) -> Self {
                Self(register::$method(self.0, other.0))
            }
        }
    )*};
}
operators! {
    Four: Add, add;
    Four: Sub, sub;
    Four: Mul, mul;
    Four: Div, div;
    Mask: BitAnd, bitand;
    Mask: BitOr, bitor;
}

impl Neg for Four {
    type Output = Self;
    #[inline(always)]
    fn neg(self) -> Self {
        Self(register::neg(self.0))
    }
}
