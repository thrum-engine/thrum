//! Pad readings and control names shared by shells, local seats and screen bindings.

use super::{bindings::Device, keys::Key};

/// A gamepad control, named the way a binding names it.
///
/// Buttons fill a `Button`, sticks a `Stick`, and the single axes, the triggers among them, an `Axis`.
/// A trigger also fills a `Button` once it is past half its travel.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Actions)]
/// struct Controls {
///     #[bind(Keys::WASD, Pad::LEFT_STICK)] walk: Stick,
///     #[bind(Key::Space, Pad::SOUTH)] jump: Button,
///     #[bind(Pad::RIGHT_TRIGGER)] throttle: Axis,
/// }
/// assert_ne!(Pad::SOUTH, Pad::EAST);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Pad(&'static str);

macro_rules! pad_names {
    ($($name:ident),* $(,)?) => {
        impl Pad {
            $(
                #[doc = concat!("The pad's ", stringify!($name), " control.")]
                #[doc = concat!("```\nlet control = thrum::Pad::", stringify!($name), ";\n```")]
                pub const $name: Self = Self(stringify!($name));
            )*

            pub(crate) const ALL: &'static [Self] = &[$(Self::$name),*];
        }
    };
}

pad_names!(
    SOUTH,
    EAST,
    WEST,
    NORTH,
    LEFT_SHOULDER,
    RIGHT_SHOULDER,
    LEFT_TRIGGER,
    RIGHT_TRIGGER,
    START,
    SELECT,
    DPAD_UP,
    DPAD_DOWN,
    DPAD_LEFT,
    DPAD_RIGHT,
    LEFT_STICK,
    RIGHT_STICK,
    DPAD,
    LEFT_STICK_X,
    LEFT_STICK_Y,
    RIGHT_STICK_X,
    RIGHT_STICK_Y,
    DPAD_X,
    DPAD_Y,
);

/// The pad's buttons in the order a shell reports them.
pub(crate) const BUTTONS: [Pad; 14] = [
    Pad::SOUTH,
    Pad::EAST,
    Pad::WEST,
    Pad::NORTH,
    Pad::LEFT_SHOULDER,
    Pad::RIGHT_SHOULDER,
    Pad::LEFT_TRIGGER,
    Pad::RIGHT_TRIGGER,
    Pad::START,
    Pad::SELECT,
    Pad::DPAD_UP,
    Pad::DPAD_DOWN,
    Pad::DPAD_LEFT,
    Pad::DPAD_RIGHT,
];

/// The analogue axes in the order a shell reports them.
pub(crate) const AXES: [Pad; 6] = [
    Pad::LEFT_STICK_X,
    Pad::LEFT_STICK_Y,
    Pad::RIGHT_STICK_X,
    Pad::RIGHT_STICK_Y,
    Pad::LEFT_TRIGGER,
    Pad::RIGHT_TRIGGER,
];

/// The bit a button has in a reading.
pub(crate) fn button_bit(pad: Pad) -> u16 {
    pad.button().map_or(0, |button| 1 << button)
}

const LEFT_TRIGGER_BUTTON: usize = 6;
const RIGHT_TRIGGER_BUTTON: usize = 7;
const STICK_DEAD_ZONE: f32 = 0.15;
const TRIGGER_DEAD_ZONE: f32 = 0.05;
/// How far a stick past half its travel counts as a press: a trigger's button, or a direction in a menu.
pub(crate) const PRESS_TRAVEL: f32 = 0.5;
/// Degrees per second a fully pushed stick turns a `Heading`, before the player's sensitivity.
pub(crate) const STICK_LOOK_RATE: f64 = 180.0;

impl Pad {
    /// Read a binding's pad name, as `Pad::SOUTH` or `Pad :: SOUTH`.
    pub(crate) fn parse(binding: &str) -> Option<Self> {
        let (head, name) = binding.rsplit_once("::")?;
        if head.trim() != "Pad" {
            return None;
        }
        Self::named(name.trim())
    }

    pub(crate) fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|pad| pad.0 == name)
    }

    /// The control's name, as a binding writes it after `Pad::`.
    ///
    /// ```
    /// assert_eq!(thrum::Pad::SOUTH.name(), "SOUTH");
    /// ```
    pub const fn name(self) -> &'static str {
        self.0
    }

    pub(crate) fn button(self) -> Option<usize> {
        BUTTONS.iter().position(|pad| *pad == self)
    }

    pub(crate) fn axis(self) -> Option<usize> {
        AXES.iter().position(|pad| *pad == self)
    }

    /// The glyph a prompt shows for this control: the face letter of the common layout, or a short name.
    ///
    /// ```
    /// assert_eq!(thrum::Pad::SOUTH.glyph(), "A");
    /// ```
    pub fn glyph(self) -> &'static str {
        match self.0 {
            "SOUTH" => "A",
            "EAST" => "B",
            "WEST" => "X",
            "NORTH" => "Y",
            "LEFT_SHOULDER" => "LB",
            "RIGHT_SHOULDER" => "RB",
            "LEFT_TRIGGER" => "LT",
            "RIGHT_TRIGGER" => "RT",
            "START" => "Menu",
            "SELECT" => "View",
            "DPAD_UP" => "D-pad Up",
            "DPAD_DOWN" => "D-pad Down",
            "DPAD_LEFT" => "D-pad Left",
            "DPAD_RIGHT" => "D-pad Right",
            "LEFT_STICK" | "LEFT_STICK_X" | "LEFT_STICK_Y" => "Left stick",
            "RIGHT_STICK" | "RIGHT_STICK_X" | "RIGHT_STICK_Y" => "Right stick",
            _ => "D-pad",
        }
    }
}

/// One key or pad button a player can bind to an action.
///
/// ```
/// use thrum::{Binding, Key, Pad};
/// assert_eq!(Binding::from(Pad::NORTH), Binding::Pad(Pad::NORTH));
/// assert_eq!(Binding::from(Key::E).label(), "E");
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Binding {
    /// A key or mouse button.
    ///
    /// ```
    /// let _ = thrum::Binding::Key(thrum::Key::E);
    /// ```
    Key(
        /// The key.
        ///
        /// ```
        /// let thrum::Binding::Key(key) = thrum::Binding::Key(thrum::Key::E) else { unreachable!() };
        /// assert_eq!(key, thrum::Key::E);
        /// ```
        Key,
    ),
    /// A pad control.
    ///
    /// ```
    /// let _ = thrum::Binding::Pad(thrum::Pad::NORTH);
    /// ```
    Pad(
        /// The pad control.
        ///
        /// ```
        /// let thrum::Binding::Pad(pad) = thrum::Binding::Pad(thrum::Pad::NORTH) else { unreachable!() };
        /// assert_eq!(pad, thrum::Pad::NORTH);
        /// ```
        Pad,
    ),
}

impl From<Key> for Binding {
    fn from(key: Key) -> Self {
        Self::Key(key)
    }
}

impl From<Pad> for Binding {
    fn from(pad: Pad) -> Self {
        Self::Pad(pad)
    }
}

impl Binding {
    /// The text a prompt shows for this binding.
    ///
    /// ```
    /// assert_eq!(thrum::Binding::Pad(thrum::Pad::EAST).label(), "B");
    /// ```
    pub fn label(self) -> String {
        match self {
            Self::Pad(pad) => pad.glyph().to_owned(),
            Self::Key(key) => key_label(key),
        }
    }

    pub(crate) fn source(self) -> String {
        match self {
            Self::Key(key) => format!("Key::{key:?}"),
            Self::Pad(pad) => format!("Pad::{}", pad.0),
        }
    }

    pub(crate) fn device(self) -> Device {
        match self {
            Self::Key(_) => Device::Keys,
            Self::Pad(_) => Device::Pad,
        }
    }
}

fn key_label(key: Key) -> String {
    match key {
        Key::Escape => "Esc".to_owned(),
        Key::MouseLeft => "Left click".to_owned(),
        Key::MouseRight => "Right click".to_owned(),
        Key::MouseMiddle => "Middle click".to_owned(),
        Key::WheelUp => "Wheel up".to_owned(),
        Key::WheelDown => "Wheel down".to_owned(),
        Key::Left => "←".to_owned(),
        Key::Right => "→".to_owned(),
        Key::Up => "↑".to_owned(),
        Key::Down => "↓".to_owned(),
        key => {
            let name = key.name();
            name.strip_prefix("Digit").unwrap_or(name).to_owned()
        }
    }
}

/// The device family a binding source belongs to, for a rebind and for a prompt.
pub(crate) fn source_device(binding: &str) -> Option<Device> {
    let head = binding.split("::").next().unwrap_or_default().trim();
    match head {
        "Pad" => Some(Device::Pad),
        "Key" | "Keys" | "Mouse" | "Pointer" => Some(Device::Keys),
        "Touch" => Some(Device::Touch),
        _ => None,
    }
}

/// The text a prompt shows for one binding source.
pub(crate) fn source_label(binding: &str) -> Option<String> {
    if let Some(pad) = Pad::parse(binding) {
        return Some(pad.glyph().to_owned());
    }
    if let Some(label) = super::bindings::parse_button_label(binding) {
        return Some(label.to_owned());
    }
    let (head, name) = binding.rsplit_once("::")?;
    let name = name.trim();
    Some(match (head.trim(), name) {
        ("Key", name) => Key::named(name).map_or_else(|| name.to_owned(), key_label),
        ("Mouse", "LEFT") => "Left click".to_owned(),
        ("Mouse", "RIGHT") => "Right click".to_owned(),
        ("Mouse", "MIDDLE") => "Middle click".to_owned(),
        ("Mouse", "WHEEL_UP") => "Wheel up".to_owned(),
        ("Mouse", "WHEEL_DOWN") => "Wheel down".to_owned(),
        ("Mouse", "wheel()") => "Wheel".to_owned(),
        ("Mouse" | "Pointer", _) => "Mouse".to_owned(),
        ("Keys", "WASD") => "WASD".to_owned(),
        ("Keys", "ARROWS") => "Arrows".to_owned(),
        ("Keys", "A_D") => "A/D".to_owned(),
        ("Keys", "W_S") => "W/S".to_owned(),
        ("Keys", "LEFT_RIGHT") => "←/→".to_owned(),
        ("Keys", "UP_DOWN") => "↑/↓".to_owned(),
        ("Touch", "look()") => "Drag".to_owned(),
        ("Touch", "pinch()") => "Pinch".to_owned(),
        // The keys a player chose one by one, from the lesser way to the greater.
        ("Keys", keys) if keys.contains('+') => {
            let keys: Vec<String> = keys
                .split('+')
                .filter_map(Key::named)
                .map(key_label)
                .collect();
            match keys.as_slice() {
                [left, right, down, up] => [up, left, down, right].map(String::as_str).join(" "),
                keys => keys.join("/"),
            }
        }
        (_, name) => name.to_owned(),
    })
}

/// One pad, from when it is plugged in until it goes. A pad that comes back is another one, because
/// neither a Mac nor a browser says which it was.
///
/// ```
/// use thrum::prelude::*;
/// fn sit_down(mut seats: LocalSeats) {
///     if let Some(pad) = seats.waiting() { seats.join(pad); }
/// }
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PadId(u64);

impl PadId {
    /// The right half of the keyboard, for a second person on it.
    pub(crate) const KEYS: Self = Self(u64::MAX);
    /// The first of the pads a tool or a test plugs in, apart from those of the machine.
    pub(crate) const PRETENDED: u64 = 1 << 32;

    pub(crate) const fn new(id: u64) -> Self {
        Self(id)
    }

    /// The number that a shell gave it.
    #[cfg(all(thrum_play, any(target_os = "macos", target_arch = "wasm32")))]
    pub(crate) const fn number(self) -> u64 {
        self.0
    }

    /// Whether this is the right half of the keyboard and not a pad.
    ///
    /// ```
    /// fn asks(pad: thrum::PadId) -> &'static str { if pad.is_keys() { "Enter" } else { "A" } }
    /// ```
    pub fn is_keys(self) -> bool {
        self == Self::KEYS
    }
}

/// One pad's state as a shell reads it, once a frame.
///
/// ```
/// let _ = thrum::__derive::PadReading::default();
/// ```
#[doc(hidden)]
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PadReading {
    /// Whether a pad is connected.
    ///
    /// ```
    /// assert!(!thrum::__derive::PadReading::default().connected);
    /// ```
    pub connected: bool,
    /// The held buttons, one bit each in the order `SOUTH, EAST, WEST, NORTH, LEFT_SHOULDER,
    /// RIGHT_SHOULDER, LEFT_TRIGGER, RIGHT_TRIGGER, START, SELECT, DPAD_UP, DPAD_DOWN, DPAD_LEFT,
    /// DPAD_RIGHT`. A trigger's bit is also set from its travel.
    ///
    /// ```
    /// assert_eq!(thrum::__derive::PadReading::default().buttons, 0);
    /// ```
    pub buttons: u16,
    /// `LEFT_STICK_X, LEFT_STICK_Y, RIGHT_STICK_X, RIGHT_STICK_Y` from −1 to 1, up and right positive,
    /// then `LEFT_TRIGGER, RIGHT_TRIGGER` from 0 to 1.
    ///
    /// ```
    /// assert_eq!(thrum::__derive::PadReading::default().axes, [0.0; 6]);
    /// ```
    pub axes: [f32; 6],
}

impl PadReading {
    pub(crate) fn held(&self, button: usize) -> bool {
        self.buttons & (1 << button) != 0
    }

    pub(crate) fn set(&mut self, button: usize, held: bool) {
        if held {
            self.buttons |= 1 << button;
        } else {
            self.buttons &= !(1 << button);
        }
    }

    /// Whether a stick or a trigger is past half its travel.
    pub(crate) fn pushed(&self) -> bool {
        self.axes.iter().any(|axis| axis.abs() > PRESS_TRAVEL)
    }

    /// This reading with some buttons let go.
    pub(crate) fn without(mut self, buttons: u16) -> Self {
        self.buttons &= !buttons;
        for (axis, button) in [(4, LEFT_TRIGGER_BUTTON), (5, RIGHT_TRIGGER_BUTTON)] {
            if buttons & (1 << button) != 0 {
                self.axes[axis] = 0.0;
            }
        }
        self
    }

    /// Add what another pad says, for a menu that every pad works.
    pub(crate) fn lay_over(&mut self, other: Self) {
        self.connected |= other.connected;
        self.buttons |= other.buttons;
        for (axis, value) in self.axes.iter_mut().zip(other.axes) {
            if value.abs() > axis.abs() {
                *axis = value;
            }
        }
    }

    /// Apply dead zones and derive the trigger buttons from their travel.
    pub(crate) fn conditioned(mut self) -> Self {
        for stick in [0, 2] {
            let [x, y] = [self.axes[stick], self.axes[stick + 1]].map(finite);
            let length = x.hypot(y);
            let scale = if length <= STICK_DEAD_ZONE {
                0.0
            } else {
                ((length - STICK_DEAD_ZONE) / (1.0 - STICK_DEAD_ZONE)).min(1.0) / length
            };
            self.axes[stick] = x * scale;
            self.axes[stick + 1] = y * scale;
        }
        for (axis, button) in [(4, LEFT_TRIGGER_BUTTON), (5, RIGHT_TRIGGER_BUTTON)] {
            let travel = finite(self.axes[axis]).clamp(0.0, 1.0);
            self.axes[axis] = if travel <= TRIGGER_DEAD_ZONE {
                0.0
            } else {
                travel
            };
            self.set(button, travel > PRESS_TRAVEL);
        }
        if !self.connected {
            return Self::default();
        }
        self
    }
}

fn finite(value: f32) -> f32 {
    if value.is_finite() { value } else { 0.0 }
}

/// A focus move or choice a pad makes in a modal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum PadIntent {
    Up,
    Down,
    Left,
    Right,
    Activate,
    Cancel,
}

impl PadIntent {
    pub(crate) fn key(self) -> Key {
        match self {
            Self::Up => Key::Up,
            Self::Down => Key::Down,
            Self::Left => Key::Left,
            Self::Right => Key::Right,
            Self::Activate => Key::Enter,
            Self::Cancel => Key::Escape,
        }
    }
}

/// The intent a pad button gives a modal.
pub(crate) fn button_intent(button: usize) -> Option<PadIntent> {
    match BUTTONS[button].0 {
        "DPAD_UP" => Some(PadIntent::Up),
        "DPAD_DOWN" => Some(PadIntent::Down),
        "DPAD_LEFT" => Some(PadIntent::Left),
        "DPAD_RIGHT" => Some(PadIntent::Right),
        "SOUTH" => Some(PadIntent::Activate),
        "EAST" => Some(PadIntent::Cancel),
        _ => None,
    }
}

/// A rumble pulse a frame function sent to this screen's pad.
///
/// ```
/// fn felt(pulses: &[thrum::RumblePulse]) -> bool { pulses.iter().any(|p| p.strength > 0.5) }
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RumblePulse {
    /// How strongly, from 0 to 1.
    ///
    /// ```
    /// fn strong(pulse: thrum::RumblePulse) -> bool { pulse.strength > 0.5 }
    /// ```
    pub strength: f32,
    /// For how many seconds.
    ///
    /// ```
    /// fn long(pulse: thrum::RumblePulse) -> bool { pulse.seconds > 0.5 }
    /// ```
    pub seconds: f32,
}
