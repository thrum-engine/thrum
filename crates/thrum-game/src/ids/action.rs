//! A tool's sampled input, before binding it to a seat and a display.
use crate::{Error, Result};

/// Sampled control changes accepted by the dev link.
#[doc(hidden)]
#[derive(Clone, Copy, PartialEq, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ActionEdit {
    /// Hold a button. The edge is supplied by the game when the hold begins.
    Hold {
        /// Whether this sample begins the hold.
        #[serde(skip)]
        edge: bool,
    },
    /// Release a held button or give steering back to the device.
    Release,
    /// Press and release across the next sample.
    Press,
    /// Steer an axis, stick, heading, aim or zoom, in turns for headings and aims.
    Steer {
        /// Value for an axis, heading or zoom, horizontal value for a stick, or an aim's yaw.
        x: f32,
        /// Vertical value for a stick, or an aim's pitch.
        #[serde(default)]
        y: f32,
    },
    /// A typed absolute heading, normalized from a steering request.
    #[serde(skip)]
    Heading {
        /// The angle supplied by the linked device.
        angle: crate::Angle,
    },
    /// A typed absolute aim, normalized from a steering request.
    #[serde(skip)]
    Aim {
        /// The turn and lift supplied by the linked device.
        aim: crate::Aim,
    },
    /// A typed zoom, normalized from a steering request.
    #[serde(skip)]
    Zoom {
        /// How many times larger things are drawn.
        times: f32,
    },
}

impl ActionEdit {
    /// Whether the edit places a look, which stays where it was put rather than being held.
    pub(crate) const fn places_look(self) -> bool {
        matches!(
            self,
            Self::Heading { .. } | Self::Aim { .. } | Self::Zoom { .. }
        )
    }

    /// Whether the edit stands while its action's context is away, as an aim holds still.
    pub(crate) const fn holds_still(self) -> bool {
        matches!(self, Self::Aim { .. } | Self::Zoom { .. })
    }

    pub(crate) fn direction(self) -> Result<(f32, f32)> {
        match self {
            Self::Release => Ok((0.0, 0.0)),
            Self::Steer { x, y } if x.is_finite() && y.is_finite() => Ok((x, y)),
            _ => Err(Error::invalid(
                "dev input",
                "expected a finite steering value",
            )),
        }
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct SeatAction {
    pub(crate) seat: usize,
    pub(crate) map: String,
    pub(crate) field: String,
    pub(crate) edit: ActionEdit,
    #[serde(default)]
    pub(crate) ticks: Option<u32>,
}

impl SeatAction {
    pub(crate) fn same_control(&self, other: &Self) -> bool {
        self.seat == other.seat && self.map == other.map && self.field == other.field
    }
}
