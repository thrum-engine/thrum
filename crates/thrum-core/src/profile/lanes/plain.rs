//! Arrays of four, for a processor that has no file of its own here.

#[derive(Clone, Copy)]
#[repr(align(16))]
pub(super) struct Lanes([f32; 4]);
pub(super) type Bits = [bool; 4];

pub(super) const ZERO: Lanes = Lanes([0.0; 4]);

macro_rules! each {
    ($($name:ident($($given:ident: $kind:ty),*) -> $out:ty { |$at:ident| $do:expr })*) => {$(
        #[inline(always)]
        pub(super) fn $name($($given: $kind),*) -> $out {
            let one = |$at: usize| $do;
            <$out>::from([one(0), one(1), one(2), one(3)])
        }
    )*};
}
each! {
    add(a: Lanes, b: Lanes) -> Lanes { |at| a.0[at] + b.0[at] }
    sub(a: Lanes, b: Lanes) -> Lanes { |at| a.0[at] - b.0[at] }
    mul(a: Lanes, b: Lanes) -> Lanes { |at| a.0[at] * b.0[at] }
    div(a: Lanes, b: Lanes) -> Lanes { |at| a.0[at] / b.0[at] }
    neg(a: Lanes) -> Lanes { |at| -a.0[at] }
    abs(a: Lanes) -> Lanes { |at| a.0[at].abs() }
    sqrt(a: Lanes) -> Lanes { |at| a.0[at].sqrt() }
    above(a: Lanes, b: Lanes) -> Bits { |at| a.0[at] > b.0[at] }
    pick(bits: Bits, yes: Lanes, no: Lanes) -> Lanes { |at| if bits[at] { yes.0[at] } else { no.0[at] } }
    bitand(a: Bits, b: Bits) -> Bits { |at| a[at] & b[at] }
    bitor(a: Bits, b: Bits) -> Bits { |at| a[at] | b[at] }
    of(parts: [f32; 4]) -> Lanes { |at| parts[at] }
    all(part: f32) -> Lanes { |_at| part }
    parts(a: Lanes) -> [f32; 4] { |at| a.0[at] }
}

impl From<[f32; 4]> for Lanes {
    #[inline(always)]
    fn from(parts: [f32; 4]) -> Self {
        Self(parts)
    }
}

#[inline(always)]
pub(super) fn any(a: Bits) -> bool {
    a[0] | a[1] | a[2] | a[3]
}

#[inline(always)]
pub(super) fn turned(rows: [Lanes; 4]) -> [Lanes; 4] {
    [0, 1, 2, 3].map(|at| Lanes(rows.map(|row| row.0[at])))
}
