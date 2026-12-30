//! Values that take a moment to arrive, for things that move and fade.

use std::collections::HashMap;

/// How long most of the way takes, in seconds.
const TIME: f32 = 0.07;
/// How little is left when the rest is dropped.
const REST: f32 = 0.002;

/// The values on their way, by the names a game gives them.
#[derive(Default)]
pub(crate) struct Eased(HashMap<u64, Value>);

struct Value {
    at: f32,
    to: f32,
    /// How far it had to go when it was last given somewhere new, so that a long way and a short one
    /// end together.
    far: f32,
    asked: bool,
}

impl Eased {
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn moving(&self) -> bool {
        self.0
            .values()
            .any(|value| value.at.to_bits() != value.to.to_bits())
    }

    /// Go on by a picture's time. What the last picture did not ask for is forgotten.
    pub(super) fn pass(&mut self, dt: f32) {
        self.0.retain(|_, value| std::mem::take(&mut value.asked));
        for value in self.0.values_mut() {
            value.at = toward(value.at, value.to, dt);
            if (value.to - value.at).abs() <= REST * value.far {
                value.at = value.to;
            }
        }
    }

    pub(super) fn ask(&mut self, key: u64, from: f32, to: f32) -> f32 {
        let value = self.0.entry(key).or_insert(Value {
            at: from,
            to: from,
            far: 0.0,
            asked: false,
        });
        if value.to.to_bits() != to.to_bits() {
            value.to = to;
            value.far = (to - value.at).abs();
        }
        value.asked = true;
        value.at
    }
}

/// A step of `dt` seconds on the way to a value, quick at first and gentle at its end.
pub(crate) fn toward(at: f32, to: f32, dt: f32) -> f32 {
    (to - at).mul_add(1.0 - (-dt.max(0.0) / TIME).exp(), at)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_goes_all_the_way_and_is_forgotten_when_nobody_asks() {
        let mut eased = Eased::default();
        assert_eq!(eased.ask(1, 5.0, 5.0).to_bits(), 5.0_f32.to_bits());
        assert_eq!(eased.ask(2, 0.0, 1.0).to_bits(), 0.0_f32.to_bits());
        let mut last = 0.0;
        let mut pictures = 0;
        while last < 1.0 {
            eased.pass(1.0 / 60.0);
            let now = eased.ask(2, 0.0, 1.0);
            assert!(now > last, "{now} {last}");
            (last, pictures) = (now, pictures + 1);
        }
        assert!((15..35).contains(&pictures), "{pictures}");
        eased.pass(0.1);
        eased.pass(0.1);
        assert_eq!(eased.ask(2, 0.0, 1.0).to_bits(), 0.0_f32.to_bits());
    }
}
