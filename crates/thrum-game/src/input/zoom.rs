//! How far in a player has gone: a magnification kept by the player's own machine.

use crate::{Data, Num, num};

/// How far in a player has gone, sampled by the player's machine: 1 at the start, 2 for everything twice as large.
///
/// The wheel of a mouse, two fingers moving or closing on a trackpad, a pinch on a touch screen, or a key
/// or a stick held over all change it, and it stays where it was left. It stops at the limits of the
/// field's `#[zoom(..)]`, or at a quarter and at four times without one.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(LocalActions)]
/// struct View {
///     #[bind(Mouse::wheel(), Touch::pinch(), Pad::DPAD_Y)]
///     #[zoom(0.5..=4.0)]
///     zoom: Zoom,
/// }
/// fn zoom(view: MyInput<View>, mut camera: Screen<Camera2d>) {
///     camera.rig().zoom = view.zoom.times().f32();
/// }
/// ```
#[derive(Data, Copy)]
#[thrum_schema("thrum::Zoom", "input::zoom")]
pub struct Zoom(Num);

impl Default for Zoom {
    fn default() -> Self {
        Self(Num::ONE)
    }
}

impl Zoom {
    /// How many times larger things are to be drawn.
    ///
    /// ```
    /// assert_eq!(thrum::Zoom::default().times(), thrum::Num::ONE);
    /// ```
    pub fn times(self) -> Num {
        self.0
    }

    pub(super) fn within(self, limits: ZoomLimits) -> Self {
        Self(self.0.clamp(num(limits.low), num(limits.high)))
    }

    /// A zoom of so many times, as a test steers it or a bot's map holds it.
    ///
    /// ```
    /// assert_eq!(thrum::Zoom::of(3).times(), 3);
    /// assert!(thrum::Zoom::of(-1).times() > 0);
    /// ```
    pub fn of(times: impl Into<Num>) -> Self {
        Self(times.into().clamp(num(LEAST), num(MOST)))
    }
}

/// No limit reaches past these.
const LEAST: f32 = 1.0 / 256.0;
const MOST: f32 = 256.0;

/// How far a `Zoom` goes out and in.
///
/// ```
/// use thrum::__derive::ZoomLimits;
/// assert_eq!(ZoomLimits::DEFAULT, ZoomLimits::new(0.25, 4.0));
/// ```
#[doc(hidden)]
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ZoomLimits {
    low: f32,
    high: f32,
}

impl ZoomLimits {
    /// The limits of a `Zoom` with no `#[zoom(..)]`.
    ///
    /// ```
    /// let _ = thrum::__derive::ZoomLimits::DEFAULT;
    /// ```
    pub const DEFAULT: Self = Self::new(0.25, 4.0);

    /// Stop between two magnifications, which the derive has checked.
    ///
    /// ```
    /// let _ = thrum::__derive::ZoomLimits::new(1.0, 8.0);
    /// ```
    pub const fn new(low: f32, high: f32) -> Self {
        Self { low, high }
    }

    /// Stop a device's zoom at the nearer limit.
    pub(crate) fn hold(self, times: f64) -> f64 {
        times.clamp(f64::from(self.low), f64::from(self.high))
    }
}
