//! Physical key names, binding syntax and the keyboard halves shared by a local seat and remaps.

macro_rules! keys {
    ($($name:ident),+ $(,)?) => {
        /// A physical key used by the local screen.
        ///
        /// ```
        /// let pause = thrum::Key::Escape;
        /// ```
        #[derive(Clone, Copy, Debug, Eq, PartialEq)]
        pub enum Key {
            $(
                #[doc = concat!("The ", stringify!($name), " input.")]
                #[doc = concat!("```\nlet input = thrum::Key::", stringify!($name), ";\n```")]
                $name,
            )+
        }

        impl Key {
            pub(crate) const COUNT: usize = 0 $(+ { let _ = stringify!($name); 1 })+;
            const ALL: [Self; Self::COUNT] = [$(Self::$name),+];

            /// Its name, as a binding writes it after `Key::`.
            pub(crate) const fn name(self) -> &'static str {
                match self { $(Self::$name => stringify!($name),)+ }
            }

            #[cfg(all(thrum_play, target_os = "macos"))]
            pub(crate) fn names() -> impl Iterator<Item = &'static str> {
                [$(stringify!($name)),+].into_iter()
            }

            /// Whether it is a button of the mouse.
            pub(crate) const fn is_mouse(self) -> bool {
                matches!(self, Self::MouseLeft | Self::MouseRight | Self::MouseMiddle)
            }

            /// Whether it is a notch of the mouse's wheel, which is never held.
            pub(crate) const fn is_wheel(self) -> bool {
                matches!(self, Self::WheelUp | Self::WheelDown)
            }

            pub(crate) fn from_index(index: usize) -> Option<Self> {
                Self::ALL.get(index).copied()
            }

            pub(crate) fn named(name: &str) -> Option<Self> {
                match name {
                    $(stringify!($name) => Some(Self::$name),)+
                    "ArrowLeft" => Some(Self::Left),
                    "ArrowRight" => Some(Self::Right),
                    "ArrowUp" => Some(Self::Up),
                    "ArrowDown" => Some(Self::Down),
                    _ => None,
                }
            }
        }
    };
}

keys!(
    A,
    B,
    C,
    D,
    E,
    F,
    G,
    H,
    I,
    J,
    K,
    L,
    M,
    N,
    O,
    P,
    Q,
    R,
    S,
    T,
    U,
    V,
    W,
    X,
    Y,
    Z,
    Left,
    Right,
    Up,
    Down,
    Escape,
    Space,
    Enter,
    Tab,
    MouseLeft,
    MouseRight,
    MouseMiddle,
    WheelUp,
    WheelDown,
    F1,
    F2,
    F3,
    F4,
    F5,
    F6,
    F7,
    F8,
    F9,
    F10,
    F11,
    F12,
    Shift,
    Digit1,
    Digit2,
    Digit3,
    Digit4,
    Digit5,
    Digit6,
    Digit7,
    Digit8,
    Digit9,
    Digit0
);

pub(crate) fn button_key(binding: &str) -> &str {
    match binding {
        "Mouse :: LEFT" | "Mouse::LEFT" => "MouseLeft",
        "Mouse :: RIGHT" | "Mouse::RIGHT" => "MouseRight",
        "Mouse :: MIDDLE" | "Mouse::MIDDLE" => "MouseMiddle",
        "Mouse::WHEEL_UP" => "WheelUp",
        "Mouse::WHEEL_DOWN" => "WheelDown",
        key => key.rsplit_once("::").map_or("", |(_, key)| key.trim()),
    }
}

/// The names of the keys that a player chose one by one, as `Keys::A+D`.
fn chosen_keys<const N: usize>(binding: &str) -> Option<[&'static str; N]> {
    let mut keys = binding.strip_prefix("Keys::")?.split('+');
    let mut names = [""; N];
    for name in &mut names {
        *name = Key::named(keys.next()?)?.name();
    }
    keys.next().is_none().then_some(names)
}

pub(crate) fn axis_keys(binding: &str) -> Option<[&'static str; 2]> {
    if let Some(chosen) = chosen_keys(binding) {
        return Some(chosen);
    }
    Some(
        match binding.rsplit_once("::").map(|(_, name)| name.trim()) {
            Some("A_D") => ["A", "D"],
            Some("LEFT_RIGHT") => ["Left", "Right"],
            Some("W_S") => ["S", "W"],
            Some("UP_DOWN") => ["Down", "Up"],
            _ => return None,
        },
    )
}

pub(crate) fn stick_keys(binding: &str) -> Option<[&'static str; 4]> {
    if let Some(chosen) = chosen_keys(binding) {
        return Some(chosen);
    }
    Some(
        match binding.rsplit_once("::").map(|(_, name)| name.trim()) {
            Some("WASD") => ["A", "D", "S", "W"],
            Some("ARROWS") => ["Left", "Right", "Down", "Up"],
            _ => return None,
        },
    )
}

/// Whether a key is on the right half of the keyboard: right of T, G and B, with the arrows and Enter.
pub(crate) const fn on_the_right(key: Key) -> bool {
    matches!(
        key,
        Key::Left
            | Key::Right
            | Key::Up
            | Key::Down
            | Key::Enter
            | Key::Y
            | Key::U
            | Key::I
            | Key::O
            | Key::P
            | Key::H
            | Key::J
            | Key::K
            | Key::L
            | Key::N
            | Key::M
    )
}

/// The half of the keyboard a source is on, and whether that is the right. The mouse is the first
/// player's.
pub(crate) fn side(source: &str) -> Option<bool> {
    let keys = axis_keys(source).map(|keys| keys[0]);
    let keys = keys.or_else(|| stick_keys(source).map(|keys| keys[0]));
    let head = source.split("::").next().unwrap_or_default().trim();
    let key = keys.or_else(|| matches!(head, "Key" | "Mouse").then(|| button_key(source)))?;
    Key::named(key).map(on_the_right)
}

#[cfg(test)]
mod tests {
    use super::{axis_keys, side, stick_keys};

    #[test]
    fn chosen_keys_have_exact_arity_and_the_physical_key_spelling() {
        assert_eq!(
            axis_keys("Keys::ArrowLeft+ArrowRight"),
            Some(["Left", "Right"])
        );
        assert_eq!(stick_keys("Keys::F+D+W+S"), Some(["F", "D", "W", "S"]));
        for wrong in [
            "Keys::",
            "Keys::A+",
            "Keys::A+D+",
            "Keys::A+Unknown",
            "Keys::A+D+S+W",
        ] {
            assert_eq!(axis_keys(wrong), None, "{wrong}");
        }
        assert_eq!(side("Keys::A+D"), Some(false));
        assert_eq!(side("Keys::ArrowLeft+ArrowRight"), Some(true));
        assert_eq!(side("Mouse::LEFT"), Some(false));
        assert_eq!(side("Pad::EAST"), None);
    }
}
