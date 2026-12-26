use super::{Four, Mask, Number, plain, register};
use crate::profile::philox2x32_10;

/// Numbers of every size and either sign, and now and then one that arithmetic treats apart.
fn draw(case: u32) -> [f32; 4] {
    [0, 1, 2, 3].map(|lane| {
        let bits = philox2x32_10(case.into(), lane);
        let apart = [0.0, -0.0, 1.0, f32::MAX, f32::MIN_POSITIVE, 1.0e-40];
        let [a, b, c, d, choice, ..] = bits.to_le_bytes();
        let any = f32::from_le_bytes([a, b, c, d]);
        let or_any = if any.is_finite() { any } else { 1.5 };
        apart
            .get(usize::from(choice % 64))
            .copied()
            .unwrap_or(or_any)
    })
}

/// The bits of four numbers, where one that is no number is as good as another.
fn bits(four: [f32; 4]) -> [u32; 4] {
    four.map(|one| {
        if one.is_nan() {
            u32::MAX
        } else {
            one.to_bits()
        }
    })
}

#[test]
fn each_of_four_is_worked_on_as_it_would_be_alone() {
    for case in 0..20_000 {
        let [a, b, c] = [0, 1, 2].map(|at| draw(case * 3 + at));
        let [x, y, z] = [a, b, c].map(|four| Four::new(four.map(Number)));
        let is = |four: Four, alone: [f32; 4]| {
            let four = four.parts().map(|one| one.0);
            assert_eq!(bits(four), bits(alone), "{case}: {a:?} {b:?} {c:?}");
        };
        let each = |alone: fn(f32, f32) -> f32| [0, 1, 2, 3].map(|at| alone(a[at], b[at]));
        is(x + y, each(|a, b| a + b));
        is(x - y, each(|a, b| a - b));
        is(x * y, each(|a, b| a * b));
        is(x / y, each(|a, b| a / b));
        is(x.max(y), each(|a, b| Number(a).max(Number(b)).0));
        is(-x, a.map(|a| -a));
        is(x.abs(), a.map(f32::abs));
        is(x.abs().sqrt(), a.map(|a| a.abs().sqrt()));
        is(Four::all(Number(a[1])), [a[1]; 4]);
        let above = x.above(y);
        let pick = |yes: fn(f32, f32, f32) -> bool| {
            [0, 1, 2, 3].map(|at| {
                if yes(a[at], b[at], c[at]) {
                    b[at]
                } else {
                    c[at]
                }
            })
        };
        is(above.pick(y, z), pick(|a, b, _| a > b));
        is(
            (above & x.above(z)).pick(y, z),
            pick(|a, b, c| a > b && a > c),
        );
        is(
            (above | x.above(z)).pick(y, z),
            pick(|a, b, c| a > b || a > c),
        );
        assert_eq!(above.any(), (0..4).any(|at| a[at] > b[at]));
        let answers = a.map(|a| a > 0.0);
        is(
            Mask::new(answers).pick(x, z),
            [0, 1, 2, 3].map(|at| if answers[at] { a[at] } else { c[at] }),
        );
        let turned = Four::turned([x, y, z, x]);
        for (at, four) in turned.into_iter().enumerate() {
            is(four, [a[at], b[at], c[at], a[at]]);
        }
    }
}

/// The arrays that a processor without a file of its own gets are only built on such a one.
#[test]
fn plain_arrays_do_what_the_registers_do() {
    for case in 0..20_000 {
        let [a, b] = [0, 1].map(|at| draw(case * 2 + at));
        macro_rules! alike {
            ($($name:ident($($given:ident),*);)*) => {$(
                assert_eq!(
                    bits(register::parts(register::$name($(register::of($given)),*))),
                    bits(plain::parts(plain::$name($(plain::of($given)),*))),
                    "{case}: {} of {a:?} {b:?}", stringify!($name)
                );
            )*};
        }
        alike! { add(a, b); sub(a, b); mul(a, b); div(a, b); neg(a); abs(a); sqrt(a); }
        macro_rules! picked {
            ($from:ident) => {{
                let [a, b] = [a, b].map($from::of);
                let [more, less] = [$from::above(a, b), $from::above(b, $from::ZERO)];
                let both = $from::pick($from::bitand(more, less), a, b);
                let either = $from::pick($from::bitor(more, less), a, $from::all(1.0));
                let turned = $from::turned([a, b, both, either])
                    .map($from::parts)
                    .map(bits);
                (turned, $from::any(more))
            }};
        }
        assert_eq!(picked!(register), picked!(plain), "{case}: {a:?} {b:?}");
    }
}
