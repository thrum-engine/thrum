//! The device side of the derive contract. The screen supplies one
//! borrowed source per map. A field asks it for its final typed value.

use super::aim::AimLimits;
use super::bindings::{ActionMap, Device, FieldBinding, InputContext, TouchBinding};
use crate::{Action, Aim, Angle, Axis, Button, Heading, Num, Pull, Stick};

impl ActionMap {
    pub(crate) fn of<A: ScreenActions>() -> Self {
        Self {
            name: crate::names::registered::<A>(),
            context: A::CONTEXT,
            fields: A::FIELDS,
        }
    }
}

/// A device sample can read one binding at a time. Action maps never
/// retain a device, the command queue or a presentation owner.
#[derive(Clone, Copy)]
pub(crate) struct Reading {
    pub(crate) context: Option<InputContext>,
    pub(crate) at_tick: bool,
    pub(crate) local: bool,
}

pub(crate) trait DeviceSource {
    fn device(&self) -> Device;
    fn bindings(
        &self,
        map: &'static str,
        fields: &'static [FieldBinding],
        name: &'static str,
        bindings: &[&str],
        visit: &mut dyn FnMut(&Field<'_>),
    );
    fn sample_context(&self, required: Option<InputContext>) -> (InputContext, bool);
    fn read_button(&self, read: Reading, field: &Field<'_>, target: &mut Button);
    fn read_pull(&self, read: Reading, field: &Field<'_>, target: &mut Pull);
    fn read_axis(&self, read: Reading, field: &Field<'_>, target: &mut Axis);
    fn read_stick(&self, read: Reading, field: &Field<'_>, target: &mut Stick);
    fn read_aim(&self, read: Reading, field: &Field<'_>, target: &mut Aim);
    fn read_zoom(&self, read: Reading, field: &Field<'_>, target: &mut crate::Zoom);
    fn read_heading(&self, read: Reading, field: &Field<'_>, target: &mut Heading);
}

/// Device input at one read of an action map.
///
/// ```
/// fn record(_: &thrum::__derive::DeviceInput<'_>) {}
/// ```
#[doc(hidden)]
pub struct DeviceInput<'a> {
    source: &'a dyn DeviceSource,
    reading: Reading,
}

impl<'a> DeviceInput<'a> {
    pub(crate) fn frame<A: ScreenActions>(source: &'a dyn DeviceSource) -> Self {
        Self {
            source,
            reading: Reading {
                context: A::CONTEXT,
                local: A::LOCAL,
                at_tick: false,
            },
        }
    }

    pub(crate) fn tick<A: ScreenActions>(source: &'a dyn DeviceSource) -> Self {
        Self {
            source,
            reading: Reading {
                context: A::CONTEXT,
                local: false,
                at_tick: true,
            },
        }
    }

    /// The device this screen's player last used.
    ///
    /// ```
    /// fn device(input: &thrum::__derive::DeviceInput<'_>) -> thrum::Device { input.device() }
    /// ```
    pub fn device(&self) -> Device {
        self.source.device()
    }

    /// Sample one field from the player's bindings for it, or the map's own.
    ///
    /// ```
    /// use thrum::{Button, LocalActions, __derive::DeviceInput};
    /// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] close: Button }
    /// fn sample(menu: &mut Menu, input: &DeviceInput<'_>) {
    ///     input.sample_field::<Menu, _>(&mut menu.close, "close", &["Key::Escape"]);
    /// }
    /// ```
    pub fn sample_field<A: ScreenActions, F: BoundField>(
        &self,
        value: &mut F,
        name: &'static str,
        bindings: &[&str],
    ) {
        self.with_field::<A>(name, bindings, |field| value.sample(field, self));
    }

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    /// Restore a field's device state after a linked edit.
    ///
    /// ```
    /// fn restore(_: &thrum::__derive::DeviceInput<'_>) {}
    /// ```
    pub fn restore_field<A: ScreenActions, F: BoundField>(
        &self,
        value: &mut F,
        name: &'static str,
        bindings: &[&str],
    ) {
        self.with_field::<A>(name, bindings, |field| value.restore_device(field, self));
    }

    pub(crate) fn with_field<A: ScreenActions>(
        &self,
        name: &'static str,
        bindings: &[&str],
        mut sample: impl FnMut(&Field<'_>),
    ) {
        self.source.bindings(
            crate::names::registered::<A>(),
            A::FIELDS,
            name,
            bindings,
            &mut sample,
        );
    }
}

/// One field of an action map as a sample reads it: its name and the bindings that fill it.
///
/// ```
/// fn bindings<'a>(field: &'a thrum::__derive::Field<'a>) -> &'a [&'a str] { field.bindings }
/// ```
#[doc(hidden)]
pub struct Field<'a> {
    pub(crate) map: &'static str,
    pub(crate) key: Option<&'a str>,
    /// The field's name in its map.
    ///
    /// ```
    /// fn name<'a>(field: &'a thrum::__derive::Field<'a>) -> &'a str { field.name }
    /// ```
    pub name: &'a str,
    /// The sources bound to the field.
    ///
    /// ```
    /// fn bindings<'a>(field: &'a thrum::__derive::Field<'a>) -> &'a [&'a str] { field.bindings }
    /// ```
    pub bindings: &'a [&'a str],
    /// Whether the player presses this button once to hold it and once more to let it go.
    pub(crate) once: bool,
}

impl<'a> Field<'a> {
    /// A field read with the given bindings and no player settings.
    ///
    /// ```
    /// let _ = thrum::__derive::Field::new("jump", &["Key::Space"]);
    /// ```
    pub const fn new(name: &'a str, bindings: &'a [&'a str]) -> Self {
        Self {
            map: "",
            key: None,
            name,
            bindings,
            once: false,
        }
    }
}

/// An action map a screen can fill from its devices.
///
/// ```
/// use thrum::{Button, LocalActions, __derive::ScreenActions};
/// #[derive(LocalActions)] struct Keys { #[bind(Key::Escape)] close: Button }
/// assert!(Keys::LOCAL);
/// ```
#[doc(hidden)]
pub trait ScreenActions: Default + Send + 'static {
    /// Restrict the device bindings to this context.
    ///
    /// ```
    /// use thrum::{Button, Actions, InputContext, __derive::ScreenActions};
    /// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
    /// assert_eq!(Controls::CONTEXT, Some(InputContext::PLAY));
    /// ```
    const CONTEXT: Option<InputContext>;

    /// Whether the map is exclusive to the screen.
    ///
    /// ```
    /// fn local<A: thrum::__derive::ScreenActions>() -> bool { A::LOCAL }
    /// ```
    const LOCAL: bool;

    /// Whether these bindings acquire the mouse.
    ///
    /// ```
    /// fn capture<A: thrum::__derive::ScreenActions>() -> bool { A::MOUSE_LOOK }
    /// ```
    const MOUSE_LOOK: bool;

    /// Touch controls declared on this action map.
    ///
    /// ```
    /// fn touch<A: thrum::__derive::ScreenActions>() -> &'static [thrum::__derive::TouchBinding] {
    ///     A::TOUCH_CONTROLS
    /// }
    /// ```
    const TOUCH_CONTROLS: &'static [TouchBinding] = &[];

    /// The map's bound fields, with their offsets and authored bindings.
    ///
    /// ```
    /// fn names<A: thrum::__derive::ScreenActions>() -> usize { A::FIELDS.len() }
    /// ```
    const FIELDS: &'static [FieldBinding] = &[];

    /// Apply the sampled device bindings to the map.
    ///
    /// ```
    /// fn sample<A: thrum::__derive::ScreenActions>(map: &mut A, input: &thrum::__derive::DeviceInput<'_>) {
    ///     map.sample(input);
    /// }
    /// ```
    fn sample(&mut self, input: &DeviceInput<'_>);

    /// The map's `Heading` or `Aim` of this name, as an aim.
    ///
    /// ```
    /// fn look<A: thrum::__derive::ScreenActions>(map: &A) -> Option<thrum::Aim> { map.look("look") }
    /// ```
    fn look(&self, _: &str) -> Option<Aim> {
        None
    }
}

/// Assign a typed action field from its authored bindings.
///
/// ```
/// fn field<F: thrum::__derive::BoundField>() {}
/// field::<thrum::Axis>();
/// ```
#[doc(hidden)]
pub trait BoundField {
    /// Which kind of action this is, as one bit: 1 a `Button`, 2 an `Axis`, 4 a `Stick`, 8 a `Heading`,
    /// 16 an `Aim`, 32 a `Pull` and 64 a `Zoom`. The compiler checks it against what each source of a map fills.
    ///
    /// ```
    /// use thrum::__derive::BoundField;
    /// assert_ne!(<thrum::Button as BoundField>::KIND, <thrum::Stick as BoundField>::KIND);
    /// ```
    const KIND: u8;

    /// Whether the action is a look that a device turns: a `Heading` or an `Aim`.
    ///
    /// ```
    /// use thrum::__derive::BoundField;
    /// assert!(<thrum::Heading as BoundField>::TURNS && !<thrum::Stick as BoundField>::TURNS);
    /// ```
    const TURNS: bool = false;

    /// Whether the look also has a pitch.
    ///
    /// ```
    /// use thrum::__derive::BoundField;
    /// assert!(<thrum::Aim as BoundField>::AIMS && !<thrum::Heading as BoundField>::AIMS);
    /// ```
    const AIMS: bool = false;

    /// This look as an aim, level for a `Heading`.
    ///
    /// ```
    /// use thrum::__derive::BoundField;
    /// assert_eq!(thrum::Heading::default().as_aim(), Some(thrum::Aim::default()));
    /// ```
    fn as_aim(&self) -> Option<Aim> {
        None
    }

    /// Apply one field's combined bindings.
    ///
    /// ```
    /// use thrum::{Axis, __derive::{BoundField, DeviceInput, Field}};
    /// fn steer(axis: &mut Axis, input: &DeviceInput<'_>) {
    ///     axis.sample(&Field::new("steer", &["Keys::A_D"]), input);
    /// }
    /// ```
    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>);

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    fn restore_device(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        self.sample(field, input);
    }
}

/// A look the player turns, whose sensitivity and direction are theirs to set.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a look",
    note = "Name a `Heading` or an `Aim` field of the action map."
)]
#[doc(hidden)]
///
/// ```
/// fn look<T: thrum::__derive::Look>() {}
/// look::<thrum::Aim>();
/// ```
pub trait Look: BoundField + Copy + 'static {}

impl Look for Heading {}
impl Look for Aim {}

impl BoundField for Button {
    const KIND: u8 = 1;

    #[cfg(feature = "dev")]
    fn restore_device(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        // Device edges were counted during polling. Keep those and any linked
        // edges from this batch, restoring only the device's down state.
        let presses = self.presses;
        self.sample(field, input);
        self.presses = presses;
    }

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_button(input.reading, field, self);
    }
}

impl BoundField for Pull {
    const KIND: u8 = 32;

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_pull(input.reading, field, self);
    }
}

impl BoundField for Axis {
    const KIND: u8 = 2;

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_axis(input.reading, field, self);
    }
}

impl BoundField for Stick {
    const KIND: u8 = 4;

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_stick(input.reading, field, self);
    }
}

impl BoundField for Aim {
    const KIND: u8 = 16;
    const TURNS: bool = true;
    const AIMS: bool = true;

    fn as_aim(&self) -> Option<Aim> {
        Some(*self)
    }

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_aim(input.reading, field, self);
    }
}

impl BoundField for crate::Zoom {
    const KIND: u8 = 64;

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_zoom(input.reading, field, self);
    }
}

impl BoundField for Heading {
    const KIND: u8 = 8;
    const TURNS: bool = true;

    fn as_aim(&self) -> Option<Aim> {
        // A heading grows to the right, as a compass bearing does, and a yaw to the left.
        Some(Aim::of(self.angle() * -1, Angle::ZERO))
    }

    fn sample(&mut self, field: &Field<'_>, input: &DeviceInput<'_>) {
        input.source.read_heading(input.reading, field, self);
    }
}

/// The field an action names.
pub(crate) fn field_of<A: ScreenActions, T>(action: Action<A, T>) -> Option<&'static FieldBinding> {
    let mut map = A::default();
    let base = std::ptr::from_ref(&map).addr();
    let at = std::ptr::from_mut((action.get_mut)(&mut map)).addr();
    let offset = at.checked_sub(base)?;
    A::FIELDS.iter().find(|field| field.offset == offset)
}

pub(crate) fn num_or_zero(value: f32) -> Num {
    if value.is_finite() {
        crate::num(value)
    } else {
        Num::ZERO
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a heading is kept as an f32 turn; the unwrapped degrees only feed its fraction"
)]
pub(crate) fn degrees_angle(degrees: f64) -> Angle {
    Angle::degrees(num_or_zero(degrees.rem_euclid(360.0) as f32))
}

#[cfg(not(thrum_flat))]
pub(crate) struct ViewTurn {
    pub(crate) map: &'static str,
    pub(crate) field: &'static str,
    pub(crate) chosen: Option<Aim>,
    pub(crate) current: Option<Aim>,
    pub(crate) replay: bool,
}

/// Where a scene has its players start to look: how far to the left and up, in degrees.
#[derive(Clone, Copy)]
pub(crate) struct FirstLook {
    pub(crate) look: LiveLook,
    pub(crate) degrees: [f32; 2],
}

/// A `Heading` or `Aim` of one action map, named without its types so a camera can keep it.
#[derive(Clone, Copy)]
pub(crate) struct LiveLook {
    pub(crate) map: &'static str,
    pub(crate) field: &'static str,
    pub(crate) limits: AimLimits,
    context: Option<InputContext>,
    device: fn(&dyn DeviceSource, &str) -> Option<Aim>,
}

impl PartialEq for LiveLook {
    fn eq(&self, other: &Self) -> bool {
        (self.map, self.field) == (other.map, other.field)
    }
}

impl LiveLook {
    /// Name the look an action turns. A look whose value a rule or screen sends has no device.
    pub(crate) fn of<A: ScreenActions, T: Look>(action: Action<A, T>) -> Self {
        let field = field_of(action);
        Self {
            map: crate::names::registered::<A>(),
            field: field.map_or("", |field| field.name),
            limits: field
                .and_then(|field| field.aim)
                .unwrap_or(AimLimits::DEFAULT),
            context: A::CONTEXT,
            device: |input, field| {
                let mut map = A::default();
                map.sample(&DeviceInput::frame::<A>(input));
                map.look(field)
            },
        }
    }

    /// Whether the player's input goes to this look, and not to a menu over the game.
    pub(crate) fn is_read(&self, input: &dyn DeviceSource) -> bool {
        input.sample_context(self.context).1
    }

    /// Where this screen's own devices have turned the look to now.
    pub(crate) fn on_device(&self, input: &dyn DeviceSource) -> Aim {
        (self.device)(input, self.field).unwrap_or_default()
    }
}
