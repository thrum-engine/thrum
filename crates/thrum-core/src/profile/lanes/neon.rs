//! The registers of a 64-bit ARM processor.
#![expect(
    unsafe_code,
    reason = "the compiler asks for it at each instruction beyond the plainest"
)]

use std::arch::aarch64::{
    float32x4_t, float64x2_t, uint32x4_t, vabsq_f32, vaddq_f32, vandq_u32, vbslq_f32, vcgtq_f32,
    vdivq_f32, vdupq_n_f32, vmaxvq_u32, vmulq_f32, vnegq_f32, vorrq_u32, vreinterpretq_f32_f64,
    vreinterpretq_f64_f32, vsqrtq_f32, vsubq_f32, vtrn1q_f32, vtrn1q_f64, vtrn2q_f32, vtrn2q_f64,
};

pub(super) type Lanes = float32x4_t;
pub(super) type Bits = uint32x4_t;

// SAFETY: a register of four has the size and the bits of an array of four, whatever they are.
pub(super) const ZERO: Lanes = unsafe { std::mem::transmute([0.0_f32; 4]) };

macro_rules! instructions {
    ($($name:ident($($given:ident: $kind:ty),*) -> $out:ty { $do:expr })*) => {$(
        #[inline(always)]
        pub(super) fn $name($($given: $kind),*) -> $out {
            // SAFETY: this file is only there in a program built for processors with NEON, and these
            // instructions touch no memory. A register of four has the size and the bits of an array.
            unsafe { $do }
        }
    )*};
}
instructions! {
    of(parts: [f32; 4]) -> Lanes { std::mem::transmute(parts) }
    all(part: f32) -> Lanes { vdupq_n_f32(part) }
    parts(a: Lanes) -> [f32; 4] { std::mem::transmute(a) }
    add(a: Lanes, b: Lanes) -> Lanes { vaddq_f32(a, b) }
    sub(a: Lanes, b: Lanes) -> Lanes { vsubq_f32(a, b) }
    mul(a: Lanes, b: Lanes) -> Lanes { vmulq_f32(a, b) }
    div(a: Lanes, b: Lanes) -> Lanes { vdivq_f32(a, b) }
    neg(a: Lanes) -> Lanes { vnegq_f32(a) }
    abs(a: Lanes) -> Lanes { vabsq_f32(a) }
    sqrt(a: Lanes) -> Lanes { vsqrtq_f32(a) }
    above(a: Lanes, b: Lanes) -> Bits { vcgtq_f32(a, b) }
    pick(bits: Bits, yes: Lanes, no: Lanes) -> Lanes { vbslq_f32(bits, yes, no) }
    bitand(a: Bits, b: Bits) -> Bits { vandq_u32(a, b) }
    bitor(a: Bits, b: Bits) -> Bits { vorrq_u32(a, b) }
    any(a: Bits) -> bool { vmaxvq_u32(a) != 0 }
    odd(a: Lanes, b: Lanes) -> Lanes { vtrn1q_f32(a, b) }
    even(a: Lanes, b: Lanes) -> Lanes { vtrn2q_f32(a, b) }
    halves(a: Lanes) -> float64x2_t { vreinterpretq_f64_f32(a) }
    whole(a: float64x2_t) -> Lanes { vreinterpretq_f32_f64(a) }
    first_halves(a: float64x2_t, b: float64x2_t) -> float64x2_t { vtrn1q_f64(a, b) }
    second_halves(a: float64x2_t, b: float64x2_t) -> float64x2_t { vtrn2q_f64(a, b) }
}

#[inline(always)]
pub(super) fn turned([a, b, c, d]: [Lanes; 4]) -> [Lanes; 4] {
    let [first, third] = two_and_two([odd(a, b), odd(c, d)]);
    let [second, fourth] = two_and_two([even(a, b), even(c, d)]);
    [first, second, third, fourth]
}

/// The first halves of two registers, and their second halves.
#[inline(always)]
fn two_and_two(of: [Lanes; 2]) -> [Lanes; 2] {
    let [a, b] = of.map(halves);
    [first_halves(a, b), second_halves(a, b)].map(whole)
}
