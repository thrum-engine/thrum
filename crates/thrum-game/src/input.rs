//! Named actions admitted to the deterministic world.

use std::marker::PhantomData;
use std::ops::{Deref, Mul};

use crate::num;
use crate::{Angle, Data, Num, Vec2, Vec3, vec2};
#[cfg(feature = "dev")]
use crate::{Result, ids::action::ActionEdit};
use aim::{Aim, AimLimits};
use packet::{Admission, Cursor};
use zoom::{Zoom, ZoomLimits};

pub(crate) mod actions;
pub(crate) mod aim;
pub(crate) mod bindings;
pub(crate) mod command;
pub(crate) mod device;
pub(crate) mod frame;
pub(crate) mod keys;
pub(crate) mod offer;
pub(crate) mod orders;
pub(crate) mod packet;
pub(crate) mod pad;
#[cfg(feature = "multiplayer")]
pub(crate) mod profile;
pub(crate) mod pull;
pub(crate) mod remap;
pub(crate) mod zoom;

/// A digital action's state and edges in the current tick.
///
/// ```
/// let button = thrum::Button::held(true);
/// assert!(button.held);
/// ```
#[derive(Data, Copy, Default, Eq)]
#[thrum_schema("thrum::Button", "input")]
pub struct Button {
    /// Whether the button is down.
    ///
    /// ```
    /// assert!(thrum::Button::held(true).held);
    /// ```
    pub held: bool,
    /// Whether one or more new presses were admitted this tick.
    ///
    /// ```
    /// assert!(!thrum::Button::default().pressed);
    /// ```
    pub pressed: bool,
    /// Whether an admitted frame put a previously held button up.
    ///
    /// ```
    /// assert!(!thrum::Button::default().released);
    /// ```
    pub released: bool,
    /// The number of new presses admitted this tick.
    ///
    /// ```
    /// assert_eq!(thrum::Button::default().presses, 0);
    /// ```
    pub presses: u8,
}

impl Button {
    /// Set the held state in a bot's map. The SDK supplies the edges.
    ///
    /// ```
    /// assert!(thrum::Button::held(true).held);
    /// ```
    pub const fn held(held: bool) -> Self {
        Self {
            held,
            pressed: false,
            released: false,
            presses: 0,
        }
    }
}

/// An action on one axis, from −1 to 1.
///
/// ```
/// use thrum::{Axis, num};
/// assert_eq!(Axis::of(2) * num(3.0), num(3.0));
/// ```
#[derive(Data, Copy, Default)]
#[thrum_schema("thrum::Axis", "input")]
pub struct Axis(Num);

impl Axis {
    /// Clamp a value to the axis's range.
    ///
    /// ```
    /// assert_eq!(thrum::Axis::of(2), thrum::Num::ONE);
    /// ```
    pub fn of(value: impl Into<Num>) -> Self {
        Self(value.into().max(-Num::ONE).min(Num::ONE))
    }
}

impl Deref for Axis {
    type Target = Num;

    fn deref(&self) -> &Num {
        &self.0
    }
}

impl From<Axis> for Num {
    fn from(value: Axis) -> Self {
        value.0
    }
}

impl PartialEq<Num> for Axis {
    fn eq(&self, other: &Num) -> bool {
        self.0 == *other
    }
}

impl PartialEq<Axis> for Num {
    fn eq(&self, other: &Axis) -> bool {
        *self == other.0
    }
}

impl PartialOrd<Num> for Axis {
    fn partial_cmp(&self, other: &Num) -> Option<std::cmp::Ordering> {
        self.0.partial_cmp(other)
    }
}

impl PartialOrd<Axis> for Num {
    fn partial_cmp(&self, other: &Axis) -> Option<std::cmp::Ordering> {
        self.partial_cmp(&other.0)
    }
}

impl<T: Into<Num>> Mul<T> for Axis {
    type Output = Num;

    fn mul(self, scale: T) -> Num {
        self.0 * scale.into()
    }
}

/// An action with two axes whose vector has length at most one.
///
/// ```
/// use thrum::{Stick, vec2};
/// assert_eq!(Stick::RIGHT * 3, vec2(3, 0));
/// ```
#[derive(Data, Copy, Default)]
#[thrum_schema("thrum::Stick", "input")]
pub struct Stick(Vec2);

impl Stick {
    /// An idle stick.
    ///
    /// ```
    /// assert_eq!(thrum::Stick::ZERO, thrum::vec2(0, 0));
    /// ```
    pub const ZERO: Self = Self(Vec2::ZERO);
    /// A stick pushed right.
    ///
    /// ```
    /// assert_eq!(thrum::Stick::RIGHT, thrum::vec2(1, 0));
    /// ```
    pub const RIGHT: Self = Self(Vec2 {
        x: Num::ONE,
        y: Num::ZERO,
    });
    /// A stick pushed left.
    ///
    /// ```
    /// assert_eq!(thrum::Stick::LEFT, thrum::vec2(-1, 0));
    /// ```
    pub const LEFT: Self = Self(Vec2::lit(-1.0, 0.0));
    /// A stick pushed up.
    ///
    /// ```
    /// assert_eq!(thrum::Stick::UP, thrum::vec2(0, 1));
    /// ```
    pub const UP: Self = Self(Vec2 {
        x: Num::ZERO,
        y: Num::ONE,
    });
    /// A stick pushed down.
    ///
    /// ```
    /// assert_eq!(thrum::Stick::DOWN, thrum::vec2(0, -1));
    /// ```
    pub const DOWN: Self = Self(Vec2::lit(0.0, -1.0));

    /// Hold the given direction, limiting its magnitude to one.
    ///
    /// ```
    /// assert_eq!(thrum::Stick::toward(thrum::vec2(3, 0)), thrum::Stick::RIGHT);
    /// ```
    pub fn toward(direction: Vec2) -> Self {
        Self(if direction.length_squared() > Num::ONE {
            direction.normalized_or_zero()
        } else {
            direction
        })
    }
}

impl Deref for Stick {
    type Target = Vec2;

    fn deref(&self) -> &Vec2 {
        &self.0
    }
}

impl From<Stick> for Vec2 {
    fn from(stick: Stick) -> Self {
        stick.0
    }
}

impl From<(Num, Num)> for Stick {
    fn from((x, y): (Num, Num)) -> Self {
        Self::toward(vec2(x, y))
    }
}

impl PartialEq<Vec2> for Stick {
    fn eq(&self, other: &Vec2) -> bool {
        self.0 == *other
    }
}

impl PartialEq<Stick> for Vec2 {
    fn eq(&self, other: &Stick) -> bool {
        *self == other.0
    }
}

impl<T: Into<Num>> Mul<T> for Stick {
    type Output = Vec2;

    fn mul(self, scale: T) -> Vec2 {
        self.0 * scale
    }
}

/// An angle sampled by a player's machine.
///
/// ```
/// use thrum::{Heading, Angle};
/// assert_eq!(Heading::of(Angle::ZERO).angle(), Angle::ZERO);
/// ```
#[derive(Data, Copy)]
#[thrum_schema("thrum::Heading", "input")]
pub struct Heading(Angle);

impl Default for Heading {
    fn default() -> Self {
        Self(Angle::ZERO)
    }
}

impl Heading {
    /// Use the given angle.
    ///
    /// ```
    /// let heading = thrum::Heading::of(thrum::Angle::ZERO);
    /// assert_eq!(heading.angle(), thrum::Angle::ZERO);
    /// ```
    pub const fn of(angle: Angle) -> Self {
        Self(angle)
    }

    /// Read the angle.
    ///
    /// ```
    /// let heading = thrum::Heading::of(thrum::Angle::ZERO);
    /// assert_eq!(heading.angle(), thrum::Angle::ZERO);
    /// ```
    pub const fn angle(self) -> Angle {
        self.0
    }

    /// Read the direction in the xy plane.
    ///
    /// ```
    /// let heading = thrum::Heading::of(thrum::Angle::ZERO);
    /// assert_eq!(heading.direction(), thrum::vec2(1, 0));
    /// ```
    pub fn direction(self) -> Vec2 {
        self.0.direction()
    }

    /// Read the direction in the xz plane.
    ///
    /// ```
    /// let heading = thrum::Heading::of(thrum::Angle::ZERO);
    /// assert_eq!(heading.direction_xz(), thrum::vec3(0, 0, -1));
    /// ```
    pub fn direction_xz(self) -> Vec3 {
        self.0.direction_xz()
    }
}

/// A typed name for an action in a map.
///
/// ```
/// use thrum::{Actions, Button};
/// #[derive(Actions)] struct Controls { #[bind(Key::Space)] jump: Button }
/// let _jump = Controls::JUMP;
/// ```
pub struct Action<A, T> {
    #[doc(hidden)]
    ///
    /// ```
    /// let action = thrum::Action::<u32, u32>::new(|value| value);
    /// let mut value = 1;
    /// *(action.get_mut)(&mut value) = 2;
    /// assert_eq!(value, 2);
    /// ```
    pub get_mut: fn(&mut A) -> &mut T,
    marker: PhantomData<fn() -> (A, T)>,
}

impl<A, T> Clone for Action<A, T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<A, T> Copy for Action<A, T> {}

impl<A, T> Action<A, T> {
    #[doc(hidden)]
    ///
    /// ```
    /// let _: thrum::Action<u32, u32> = thrum::Action::new(|value| value);
    /// ```
    pub const fn new(get_mut: fn(&mut A) -> &mut T) -> Self {
        Self {
            get_mut,
            marker: PhantomData,
        }
    }
}

#[doc(hidden)]
///
/// ```
/// use thrum::{Axis, __derive::ActionField};
/// assert_eq!(<Axis as ActionField>::AXIS_BITS, 16);
/// ```
pub trait ActionField: Clone + Default {
    /// What the dev link calls this field.
    #[cfg(feature = "dev")]
    #[doc(hidden)]
    const DEV_KIND: &'static str = "value";

    #[cfg(feature = "dev")]
    #[doc(hidden)]
    // Returns the typed edit for the queue. An idle axis or stick is a release.
    fn dev_control(&mut self, _: &ActionEdit) -> Result<ActionEdit> {
        Err(crate::Error::invalid(
            "dev input",
            "that value is not a bound action",
        ))
    }

    ///
    /// ```
    /// fn bits<A: ::thrum::__derive::ActionField>() -> usize { A::AXIS_BITS }
    /// ```
    const AXIS_BITS: usize;
    ///
    /// ```
    /// fn bytes<A: ::thrum::__derive::ActionField>() -> usize { A::ACTION_BYTES }
    /// ```
    const ACTION_BYTES: usize;
    ///
    /// ```
    /// fn write<A: ::thrum::__derive::ActionField>(value: &A, cursor: &mut thrum::__derive::InputCursor<'_>) {
    ///     value.pack(cursor);
    /// }
    /// ```
    fn pack(&self, cursor: &mut Cursor<'_>);
    ///
    /// ```
    /// fn read<A: ::thrum::__derive::ActionField>(value: &mut A, cursor: &mut thrum::__derive::InputCursor<'_>) {
    ///     value.unpack(cursor);
    /// }
    /// ```
    fn unpack(&mut self, cursor: &mut Cursor<'_>);
    ///
    /// ```
    /// fn apply<A: ::thrum::__derive::ActionField>(value: &mut A, sample: &A, last: &mut A) {
    ///     value.admit(sample, last, thrum::__derive::InputAdmission::Sample);
    /// }
    /// ```
    fn admit(&mut self, sample: &Self, last: &mut Self, admission: Admission);
    /// Hold an admitted `Aim` within its field's pitch limits. Other actions have none.
    ///
    /// ```
    /// use thrum::__derive::{ActionField, AimLimits};
    /// fn hold<A: ActionField>(value: &mut A) { value.limit(AimLimits::DEFAULT); }
    /// ```
    fn limit(&mut self, _: AimLimits) {}
    /// Hold an admitted `Zoom` within its field's limits. Other actions have none.
    ///
    /// ```
    /// use thrum::__derive::{ActionField, ZoomLimits};
    /// fn hold<A: ActionField>(value: &mut A) { value.limit_zoom(ZoomLimits::DEFAULT); }
    /// ```
    fn limit_zoom(&mut self, _: ZoomLimits) {}
    ///
    /// ```
    /// fn release<A: ::thrum::__derive::ActionField>(value: &mut A) { value.finish_sample(); }
    /// ```
    fn finish_sample(&mut self) {}
    ///
    /// ```
    /// fn restore<A: ::thrum::__derive::ActionField>(value: &mut A, admitted: &A, last: &A) { value.resume_sample(admitted, last); }
    /// ```
    fn resume_sample(&mut self, admitted: &Self, _: &Self) {
        self.clone_from(admitted);
    }
    /// Add the test's controls to the screen's devices by the rule that adds a pad to a keyboard.
    ///
    /// ```
    /// fn add<A: ::thrum::__derive::ActionField>(sample: &mut A, controls: &A) { sample.combine_controls(controls); }
    /// ```
    fn combine_controls(&mut self, controls: &Self);
    /// Whether this button went down or up this tick. What is steered never does.
    ///
    /// ```
    /// fn pressed<A: ::thrum::__derive::ActionField>(value: &A) -> bool { value.changed_by_a_press() }
    /// ```
    fn changed_by_a_press(&self) -> bool {
        false
    }
}

impl ActionField for Button {
    #[cfg(feature = "dev")]
    const DEV_KIND: &'static str = "button";

    #[cfg(feature = "dev")]
    fn dev_control(&mut self, edit: &ActionEdit) -> Result<ActionEdit> {
        match *edit {
            ActionEdit::Hold { edge } => {
                self.held = true;
                self.released = false;
                if edge {
                    self.presses = self.presses.wrapping_add(1) & 3;
                }
            }
            ActionEdit::Release => {
                self.held = false;
                self.released = false;
            }
            ActionEdit::Press => {
                self.presses = self.presses.wrapping_add(1) & 3;
                self.held = true;
                self.released = true;
            }
            ActionEdit::Steer { .. }
            | ActionEdit::Heading { .. }
            | ActionEdit::Aim { .. }
            | ActionEdit::Zoom { .. } => {
                return Err(crate::Error::invalid(
                    "dev input",
                    "a button cannot be steered",
                ));
            }
        }
        Ok(*edit)
    }

    const AXIS_BITS: usize = 3;
    const ACTION_BYTES: usize = 0;

    fn pack(&self, cursor: &mut Cursor<'_>) {
        cursor.put_bits(3, u64::from(self.held) | u64::from(self.presses & 3) << 1);
    }

    fn unpack(&mut self, cursor: &mut Cursor<'_>) {
        let bits = cursor.take_bits(3);
        *self = Self::held(bits & 1 != 0);
        self.presses = ((bits >> 1) & 3) as u8;
    }

    fn admit(&mut self, sample: &Self, last: &mut Self, admission: Admission) {
        let (held, presses) = match admission {
            Admission::Sample => {
                let presses = sample.presses.wrapping_sub(last.presses) & 3;
                last.presses = sample.presses;
                (sample.held, presses)
            }
            Admission::Bot => (sample.held, u8::from(sample.held && !last.held)),
            Admission::Repeat => (self.held, 0),
            Admission::Neutral => (false, 0),
        };
        *self = Self {
            held,
            presses,
            pressed: presses > 0,
            released: !held && last.held,
        };
        last.held = held;
    }

    fn finish_sample(&mut self) {
        if self.released {
            self.held = false;
            self.released = false;
        }
    }

    fn resume_sample(&mut self, admitted: &Self, last: &Self) {
        *self = Self::held(admitted.held);
        self.presses = last.presses;
    }

    // The device sample kept the presses the test counted into it, so only the down state and a
    // one-tick press are the controls' to add: held while either holds, let go after this sample
    // only when neither holds on.
    fn combine_controls(&mut self, controls: &Self) {
        let device_held = self.held;
        let controls_hold = controls.held && !controls.released;
        self.held |= controls.held;
        self.released = (self.released || controls.released) && !device_held && !controls_hold;
    }

    fn changed_by_a_press(&self) -> bool {
        self.pressed || self.released
    }
}

fn pack_axis(value: Num, cursor: &mut Cursor<'_>) {
    let counts = (value * Num::from(32767)).round().to_i32();
    let signed = i16::try_from(counts).expect("action axis is in range");
    cursor.put_bits(16, u64::from(u16::from_le_bytes(signed.to_le_bytes())));
}

fn unpack_axis(cursor: &mut Cursor<'_>) -> Num {
    let bits = u16::try_from(cursor.take_bits(16)).expect("16-bit axis");
    let counts = i16::from_le_bytes(bits.to_le_bytes());
    Num::from(i32::from(counts).max(-32767)) / Num::from(32767)
}

impl ActionField for Axis {
    #[cfg(feature = "dev")]
    const DEV_KIND: &'static str = "axis";

    #[cfg(feature = "dev")]
    fn dev_control(&mut self, edit: &ActionEdit) -> Result<ActionEdit> {
        let (x, _) = edit.direction()?;
        *self = Self::of(x);
        Ok(if x == 0.0 { ActionEdit::Release } else { *edit })
    }

    const AXIS_BITS: usize = 16;
    const ACTION_BYTES: usize = 0;
    fn pack(&self, cursor: &mut Cursor<'_>) {
        pack_axis(self.0, cursor);
    }
    fn unpack(&mut self, cursor: &mut Cursor<'_>) {
        self.0 = unpack_axis(cursor);
    }
    fn admit(&mut self, sample: &Self, _: &mut Self, admission: Admission) {
        match admission {
            Admission::Sample | Admission::Bot => *self = *sample,
            Admission::Neutral => *self = Self::default(),
            Admission::Repeat => {}
        }
    }
    fn combine_controls(&mut self, controls: &Self) {
        *self = Self::of(self.0 + controls.0);
    }
}

impl ActionField for Stick {
    #[cfg(feature = "dev")]
    const DEV_KIND: &'static str = "stick";

    #[cfg(feature = "dev")]
    fn dev_control(&mut self, edit: &ActionEdit) -> Result<ActionEdit> {
        let (x, y) = edit.direction()?;
        *self = Self::toward(vec2(x, y));
        Ok(if x == 0.0 && y == 0.0 {
            ActionEdit::Release
        } else {
            *edit
        })
    }

    const AXIS_BITS: usize = 32;
    const ACTION_BYTES: usize = 0;
    fn pack(&self, cursor: &mut Cursor<'_>) {
        pack_axis(self.x, cursor);
        pack_axis(self.y, cursor);
    }
    fn unpack(&mut self, cursor: &mut Cursor<'_>) {
        let x = unpack_axis(cursor);
        let y = unpack_axis(cursor);
        *self = Self::toward(vec2(x, y));
    }
    fn admit(&mut self, sample: &Self, _: &mut Self, admission: Admission) {
        match admission {
            Admission::Sample | Admission::Bot => *self = *sample,
            Admission::Neutral => *self = Self::ZERO,
            Admission::Repeat => {}
        }
    }
    fn combine_controls(&mut self, controls: &Self) {
        *self = Self::toward(self.0 + controls.0);
    }
}

impl ActionField for Heading {
    #[cfg(feature = "dev")]
    const DEV_KIND: &'static str = "heading";

    #[cfg(feature = "dev")]
    fn dev_control(&mut self, edit: &ActionEdit) -> Result<ActionEdit> {
        let angle = match *edit {
            ActionEdit::Release => {
                *self = Self::default();
                return Ok(ActionEdit::Release);
            }
            ActionEdit::Heading { angle } => angle,
            _ => Angle::turns(edit.direction()?.0),
        };
        *self = Self::of(angle);
        // An angle is a position, not a held direction, even at zero turns.
        Ok(ActionEdit::Heading { angle })
    }

    const AXIS_BITS: usize = 0;
    const ACTION_BYTES: usize = 4;
    fn pack(&self, cursor: &mut Cursor<'_>) {
        cursor.put_action(self.0.input_bits().to_le_bytes());
    }
    fn unpack(&mut self, cursor: &mut Cursor<'_>) {
        self.0 = Angle::from_input_bits(u32::from_le_bytes(cursor.take_action()));
    }
    fn admit(&mut self, sample: &Self, _: &mut Self, admission: Admission) {
        if matches!(admission, Admission::Sample | Admission::Bot) {
            *self = *sample;
        }
    }
    // An angle is a position and two cannot be added: a heading the test steered stands in for
    // the screen's.
    fn combine_controls(&mut self, controls: &Self) {
        if *controls != Self::default() {
            *self = *controls;
        }
    }
}

impl ActionField for Aim {
    #[cfg(feature = "dev")]
    const DEV_KIND: &'static str = "aim";

    #[cfg(feature = "dev")]
    fn dev_control(&mut self, edit: &ActionEdit) -> Result<ActionEdit> {
        let aim = match *edit {
            ActionEdit::Release => {
                *self = Self::default();
                return Ok(ActionEdit::Release);
            }
            ActionEdit::Aim { aim } => aim,
            _ => {
                let (yaw, pitch) = edit.direction()?;
                Self::of(Angle::turns(yaw), Angle::turns(pitch))
            }
        };
        *self = aim;
        // Like a heading, an aim is a position and not a held direction, even at zero.
        Ok(ActionEdit::Aim { aim })
    }

    const AXIS_BITS: usize = 0;
    const ACTION_BYTES: usize = 8;

    fn pack(&self, cursor: &mut Cursor<'_>) {
        cursor.put_action(self.yaw.input_bits().to_le_bytes());
        cursor.put_action(self.pitch.input_bits().to_le_bytes());
    }

    fn unpack(&mut self, cursor: &mut Cursor<'_>) {
        self.yaw = Angle::from_input_bits(u32::from_le_bytes(cursor.take_action()));
        self.pitch = Angle::from_input_bits(u32::from_le_bytes(cursor.take_action()));
    }

    fn admit(&mut self, sample: &Self, _: &mut Self, admission: Admission) {
        if matches!(admission, Admission::Sample | Admission::Bot) {
            *self = *sample;
        }
    }

    fn limit(&mut self, limits: AimLimits) {
        *self = self.within(limits);
    }

    // As for a heading: an aim the test steered stands in for the screen's.
    fn combine_controls(&mut self, controls: &Self) {
        if *controls != Self::default() {
            *self = *controls;
        }
    }
}

impl ActionField for Zoom {
    #[cfg(feature = "dev")]
    const DEV_KIND: &'static str = "zoom";

    /// Steer its `x` to so many times.
    #[cfg(feature = "dev")]
    fn dev_control(&mut self, edit: &ActionEdit) -> Result<ActionEdit> {
        let times = match *edit {
            ActionEdit::Release => {
                *self = Self::default();
                return Ok(ActionEdit::Release);
            }
            ActionEdit::Zoom { times } => times,
            _ => edit.direction()?.0,
        };
        if times <= 0.0 {
            return Err(crate::Error::invalid(
                "dev input",
                "a zoom is steered to how many times larger things are drawn, which is more than 0",
            ));
        }
        *self = Self::of(num(times));
        // Like an aim, it is a place and not a held direction.
        Ok(ActionEdit::Zoom { times })
    }

    const AXIS_BITS: usize = 0;
    const ACTION_BYTES: usize = 4;

    fn pack(&self, cursor: &mut Cursor<'_>) {
        cursor.put_action(self.times().float().to_bits().to_le_bytes());
    }

    fn unpack(&mut self, cursor: &mut Cursor<'_>) {
        let times = f32::from_bits(u32::from_le_bytes(cursor.take_action()));
        // It comes over the wire, so it may be no number at all.
        *self = if times.is_finite() {
            Self::of(num(times))
        } else {
            Self::default()
        };
    }

    fn admit(&mut self, sample: &Self, _: &mut Self, admission: Admission) {
        if matches!(admission, Admission::Sample | Admission::Bot) {
            *self = *sample;
        }
    }

    fn limit_zoom(&mut self, limits: ZoomLimits) {
        *self = self.within(limits);
    }

    // As for an aim: a zoom the test steered stands in for the screen's.
    fn combine_controls(&mut self, controls: &Self) {
        if *controls != Self::default() {
            *self = *controls;
        }
    }
}

#[cfg(feature = "dev")]
pub(crate) mod linked;
