//! The registers of WebAssembly.

use std::arch::wasm32::{
    f32x4, f32x4_abs, f32x4_add, f32x4_div, f32x4_extract_lane, f32x4_gt, f32x4_mul, f32x4_neg,
    f32x4_splat, f32x4_sqrt, f32x4_sub, u32x4_shuffle, u64x2_shuffle, v128, v128_and,
    v128_any_true, v128_bitselect, v128_or,
};

pub(super) type Lanes = v128;
pub(super) type Bits = v128;

pub(super) const ZERO: Lanes = f32x4(0.0, 0.0, 0.0, 0.0);

macro_rules! instructions {
    ($($name:ident($($given:ident: $kind:ty),*) -> $out:ty { $do:expr })*) => {$(
        #[inline(always)]
        pub(super) fn $name($($given: $kind),*) -> $out {
            $do
        }
    )*};
}
instructions! {
    all(part: f32) -> Lanes { f32x4_splat(part) }
    add(a: Lanes, b: Lanes) -> Lanes { f32x4_add(a, b) }
    sub(a: Lanes, b: Lanes) -> Lanes { f32x4_sub(a, b) }
    mul(a: Lanes, b: Lanes) -> Lanes { f32x4_mul(a, b) }
    div(a: Lanes, b: Lanes) -> Lanes { f32x4_div(a, b) }
    neg(a: Lanes) -> Lanes { f32x4_neg(a) }
    abs(a: Lanes) -> Lanes { f32x4_abs(a) }
    sqrt(a: Lanes) -> Lanes { f32x4_sqrt(a) }
    above(a: Lanes, b: Lanes) -> Bits { f32x4_gt(a, b) }
    pick(bits: Bits, yes: Lanes, no: Lanes) -> Lanes { v128_bitselect(yes, no, bits) }
    bitand(a: Bits, b: Bits) -> Bits { v128_and(a, b) }
    bitor(a: Bits, b: Bits) -> Bits { v128_or(a, b) }
    any(a: Bits) -> bool { v128_any_true(a) }
}

#[inline(always)]
pub(super) fn of([a, b, c, d]: [f32; 4]) -> Lanes {
    f32x4(a, b, c, d)
}

#[inline(always)]
pub(super) fn parts(a: Lanes) -> [f32; 4] {
    [
        f32x4_extract_lane::<0>(a),
        f32x4_extract_lane::<1>(a),
        f32x4_extract_lane::<2>(a),
        f32x4_extract_lane::<3>(a),
    ]
}

#[inline(always)]
pub(super) fn turned([a, b, c, d]: [Lanes; 4]) -> [Lanes; 4] {
    let low = [
        u32x4_shuffle::<0, 4, 1, 5>(a, b),
        u32x4_shuffle::<0, 4, 1, 5>(c, d),
    ];
    let high = [
        u32x4_shuffle::<2, 6, 3, 7>(a, b),
        u32x4_shuffle::<2, 6, 3, 7>(c, d),
    ];
    [
        u64x2_shuffle::<0, 2>(low[0], low[1]),
        u64x2_shuffle::<1, 3>(low[0], low[1]),
        u64x2_shuffle::<0, 2>(high[0], high[1]),
        u64x2_shuffle::<1, 3>(high[0], high[1]),
    ]
}
