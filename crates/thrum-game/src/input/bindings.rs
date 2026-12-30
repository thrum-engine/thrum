//! Bindings declared by the action map. These values describe a layout
//! without retaining the controls or a particular screen.

use super::aim::AimLimits;

/// The action maps driven by a screen's devices.
///
/// ```
/// const SHOP: thrum::InputContext = thrum::InputContext::new("shop");
/// assert_ne!(SHOP, thrum::InputContext::PLAY);
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct InputContext(pub(crate) &'static str);

impl InputContext {
    /// The initial context for a shared action map.
    ///
    /// ```
    /// assert_eq!(thrum::InputContext::default(), thrum::InputContext::PLAY);
    /// ```
    pub const PLAY: Self = Self::new("play");

    pub(crate) const MODAL: Self = Self::new("thrum:modal");

    /// Name a context.
    ///
    /// ```
    /// const DIALOGUE: thrum::InputContext = thrum::InputContext::new("dialogue");
    /// ```
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }
}

impl Default for InputContext {
    fn default() -> Self {
        Self::PLAY
    }
}

/// The kind of device a player last used on this screen.
///
/// ```
/// use thrum::{Button, Device, LocalActions, MyInput};
/// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape, Pad::EAST)] close: Button }
/// fn on_pad(menu: MyInput<Menu>) -> bool { menu.device() == Device::Pad }
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Device {
    /// The keyboard and mouse.
    ///
    /// ```
    /// let _ = thrum::Device::Keys;
    /// ```
    #[default]
    Keys,
    /// A gamepad.
    ///
    /// ```
    /// let _ = thrum::Device::Pad;
    /// ```
    Pad,
    /// A touch screen.
    ///
    /// ```
    /// let _ = thrum::Device::Touch;
    /// ```
    Touch,
}

/// A touch control declared on an action map field via `#[bind(Touch::..)]`.
///
/// ```
/// let stick = thrum::__derive::TouchBinding::Stick;
/// assert_eq!(stick, thrum::__derive::TouchBinding::Stick);
/// ```
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TouchBinding {
    /// Two-axis virtual thumb stick on the left half of the screen.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::Stick;
    /// ```
    Stick,
    /// Horizontal axis of the virtual thumb stick.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::StickX;
    /// ```
    StickX,
    /// Horizontal drag anywhere on the screen.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::DragX;
    /// ```
    DragX,
    /// A drawn touch button with a label.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::Button("Jump");
    /// ```
    Button(
        /// The label shown on the touch button.
        ///
        /// ```
        /// let thrum::__derive::TouchBinding::Button(label) = thrum::__derive::TouchBinding::Button("Jump") else { unreachable!() };
        /// assert_eq!(label, "Jump");
        /// ```
        &'static str,
    ),
    /// A tap anywhere not consumed by a button or stick.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::Tap;
    /// ```
    Tap,
    /// Horizontal look drag on the half of the screen with no stick.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::LookX;
    /// ```
    LookX,
    /// Look drag in both directions on the half of the screen with no stick.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::Look;
    /// ```
    Look,
    /// Two fingers moved apart or together, where neither is on a button or the stick.
    ///
    /// ```
    /// let _ = thrum::__derive::TouchBinding::Pinch;
    /// ```
    Pinch,
}

/// One bound field of an action map, as the derive declares it.
///
/// ```
/// use thrum::{Button, LocalActions, __derive::ScreenActions};
/// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] close: Button }
/// assert_eq!(Menu::FIELDS[0].name, "close");
/// ```
#[doc(hidden)]
#[derive(Clone, Copy, Debug)]
pub struct FieldBinding {
    /// The field's name.
    ///
    /// ```
    /// fn name(field: &thrum::__derive::FieldBinding) -> &'static str { field.name }
    /// ```
    pub name: &'static str,
    /// The field's offset in the map.
    ///
    /// ```
    /// fn offset(field: &thrum::__derive::FieldBinding) -> usize { field.offset }
    /// ```
    pub offset: usize,
    /// The bindings the map authored.
    ///
    /// ```
    /// fn bindings(field: &thrum::__derive::FieldBinding) -> &'static [&'static str] { field.bindings }
    /// ```
    pub bindings: &'static [&'static str],
    /// The pitch limits of an `Aim` field.
    ///
    /// ```
    /// fn aims(field: &thrum::__derive::FieldBinding) -> bool { field.aim.is_some() }
    /// ```
    pub aim: Option<AimLimits>,
    /// How far a `Zoom` field goes out and in.
    ///
    /// ```
    /// fn zooms(field: &thrum::__derive::FieldBinding) -> bool { field.zoom.is_some() }
    /// ```
    pub zoom: Option<crate::input::zoom::ZoomLimits>,
    /// What kind of action it is, as `BoundField::KIND`.
    ///
    /// ```
    /// fn turns(field: &thrum::__derive::FieldBinding) -> bool { field.kind == 8 }
    /// ```
    pub kind: u8,
    /// What a player reads for it.
    ///
    /// ```
    /// use thrum::{Button, LocalActions, __derive::ScreenActions};
    /// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] go_back: Button }
    /// assert_eq!(Menu::FIELDS[0].label, "Go back");
    /// ```
    pub label: &'static str,
    /// Whether it is a button that does its work for as long as it is held.
    ///
    /// ```
    /// use thrum::{Button, LocalActions, __derive::ScreenActions};
    /// #[derive(LocalActions)] struct Eyes { #[bind(Key::Z)] #[hold] squint: Button }
    /// assert!(Eyes::FIELDS[0].holds);
    /// ```
    pub holds: bool,
}

impl FieldBinding {
    /// Whether it is a look, whose sensitivity and direction are the player's.
    pub(crate) const fn turns(&self) -> bool {
        self.kind & (8 | 16) != 0
    }
}

/// One action map: its fields and the context they are read in.
///
/// ```
/// fn count(maps: &[thrum::__derive::ActionMap]) -> usize { maps.len() }
/// ```
#[doc(hidden)]
#[derive(Clone, Copy)]
pub struct ActionMap {
    pub(crate) name: &'static str,
    pub(crate) context: Option<InputContext>,
    pub(crate) fields: &'static [FieldBinding],
}

impl ActionMap {
    /// The name of one of its fields in the player's bindings.
    pub(crate) fn key(&self, field: &FieldBinding) -> String {
        field_key(self.name, field.name)
    }
}

/// The key naming one field of an action map in the remap table.
pub(crate) fn field_key(map: &str, field: &str) -> String {
    format!("{}.{field}", crate::names::presented(map))
}

pub(crate) const WHEEL: &str = "Mouse::wheel()";

/// Extract the string label from a stringified `Touch::button("...")` binding.
pub(crate) fn parse_button_label(binding: &str) -> Option<&str> {
    let trimmed = binding.trim();
    let rest = trimmed
        .strip_prefix("Touch")?
        .trim_start()
        .strip_prefix("::")?
        .trim_start()
        .strip_prefix("button")?
        .trim_start()
        .strip_prefix('(')?
        .trim()
        .strip_suffix(')')?
        .trim();
    rest.strip_prefix('"')?.strip_suffix('"')
}

pub(crate) fn is_touch_call(binding: &str, method: &str) -> bool {
    let Some(rest) = binding
        .trim()
        .strip_prefix("Touch")
        .and_then(|s| s.trim_start().strip_prefix("::"))
        .and_then(|s| s.trim_start().strip_prefix(method))
    else {
        return false;
    };
    rest.trim() == "()"
}
