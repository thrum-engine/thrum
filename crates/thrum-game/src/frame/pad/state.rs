//! The pad reading and stick turns retained by a single screen.

use crate::input::pad::{PRESS_TRAVEL, Pad, PadIntent, PadReading, STICK_LOOK_RATE};

/// The pad as the screen last read it.
#[derive(Default)]
pub(crate) struct PadState {
    /// The shell's last reading as it arrived, before dead zones.
    pub(crate) raw: PadReading,
    pub(crate) reading: PadReading,
    /// Integrated stick turns in degrees, one for each stick axis.
    pub(crate) turned: [f64; 4],
    stick_direction: Option<PadIntent>,
}

impl PadState {
    pub(crate) fn connected(&self) -> bool {
        self.reading.connected
    }

    pub(crate) fn axis(&self, axis: usize) -> f32 {
        self.reading.axes[axis]
    }

    pub(crate) fn dpad(&self) -> [f32; 2] {
        let held = |button: Pad| {
            f32::from(u8::from(
                self.reading.held(button.button().expect("button")),
            ))
        };
        [
            held(Pad::DPAD_RIGHT) - held(Pad::DPAD_LEFT),
            held(Pad::DPAD_UP) - held(Pad::DPAD_DOWN),
        ]
    }

    pub(crate) fn turn(&mut self, dt: f32) {
        if !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for (axis, turned) in self.turned.iter_mut().enumerate() {
            *turned += f64::from(self.reading.axes[axis]) * STICK_LOOK_RATE * f64::from(dt);
        }
    }

    /// The left stick as a menu direction, held past half its travel.
    pub(crate) fn stick_direction(&mut self) -> (Option<PadIntent>, Option<PadIntent>) {
        let [x, y] = [self.reading.axes[0], self.reading.axes[1]];
        let now = if y.abs() >= x.abs() && y.abs() > PRESS_TRAVEL {
            Some(if y > 0.0 {
                PadIntent::Up
            } else {
                PadIntent::Down
            })
        } else if x.abs() > PRESS_TRAVEL {
            Some(if x > 0.0 {
                PadIntent::Right
            } else {
                PadIntent::Left
            })
        } else {
            None
        };
        let before = std::mem::replace(&mut self.stick_direction, now);
        if before == now {
            (None, None)
        } else {
            (before, now)
        }
    }

    /// Whether the reading moved a stick or a trigger past half its travel.
    pub(crate) fn pushed(&self) -> bool {
        self.reading.pushed()
    }
}
