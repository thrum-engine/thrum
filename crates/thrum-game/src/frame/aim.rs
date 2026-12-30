//! Each `Aim` this screen's player turns, kept between ticks and ahead of them.

use crate::{
    Aim, Angle,
    input::{
        aim::AimLimits,
        bindings::{ActionMap, InputContext},
        device::degrees_angle,
        pad::STICK_LOOK_RATE,
        remap::Remap,
    },
};

/// Degrees turned for each count of raw mouse movement. Raw counts carry no pointer acceleration,
/// so a full turn takes the same distance of the hand at any speed.
const MOUSE_DEGREES: f64 = 0.07;
/// Degrees a second a fully pushed stick turns, and lifts: the view is wider than it is tall, so
/// the same push lifts it less.
const STICK_DEGREES: [f64; 2] = [STICK_LOOK_RATE, 120.0];

/// What turned a look.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LookSource {
    Mouse,
    Touch,
    LeftStick,
    RightStick,
}

impl LookSource {
    fn parse(binding: &str) -> Option<Self> {
        let (device, control) = binding.split_once("::")?;
        let named = |name: &str| {
            control
                .chars()
                .filter(|c| !c.is_whitespace())
                .eq(name.chars())
        };
        Some(match device.trim() {
            "Mouse" if named("look()") => Self::Mouse,
            "Touch" if named("look()") => Self::Touch,
            "Pad" if named("LEFT_STICK") => Self::LeftStick,
            "Pad" if named("RIGHT_STICK") => Self::RightStick,
            _ => return None,
        })
    }
}

struct Turned {
    map: &'static str,
    field: &'static str,
    /// The field's name in the player's bindings.
    key: String,
    context: Option<InputContext>,
    limits: AimLimits,
    bindings: &'static [&'static str],
    /// Degrees, kept within one turn.
    yaw: f64,
    /// Degrees, never past the limits, so a hand that turns round is followed at once.
    pitch: f64,
}

impl Turned {
    fn reads(&self, source: LookSource, remap: &Remap) -> bool {
        let is = |binding: &str| LookSource::parse(binding) == Some(source);
        match remap.binding(&self.key) {
            Some(bindings) => bindings.iter().any(|binding| is(binding)),
            None => self.bindings.iter().any(|binding| is(binding)),
        }
    }

    fn active(&self, context: InputContext) -> bool {
        self.context.is_none_or(|own| own == context)
    }

    fn value(&self) -> Aim {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a pitch within its limits is kept as an f32 turn"
        )]
        let pitch = Angle::degrees(crate::num(self.pitch as f32));
        Aim::of(degrees_angle(self.yaw), pitch)
    }
}

/// The looks of every action map this screen samples.
#[derive(Default)]
pub(crate) struct Aims(Vec<Turned>);

impl Aims {
    /// Start keeping the aims of these maps. A map already kept stays where it is.
    pub(crate) fn watch(&mut self, maps: impl Iterator<Item = ActionMap>) {
        for map in maps {
            for field in map.fields {
                let Some(limits) = field.aim else { continue };
                if self.find(map.name, field.name).is_some() {
                    continue;
                }
                self.0.push(Turned {
                    map: map.name,
                    field: field.name,
                    key: map.key(field),
                    context: map.context,
                    limits,
                    bindings: field.bindings,
                    yaw: 0.0,
                    pitch: limits.hold_degrees(0.0),
                });
            }
        }
    }

    /// Turn one to here, in degrees to the left and up. False for a look that is kept elsewhere.
    pub(super) fn begin(&mut self, map: &str, field: &str, [left, up]: [f32; 2]) -> bool {
        let mut known = self.0.iter_mut();
        let Some(aim) = known.find(|aim| aim.field == field && aim.map == map) else {
            return false;
        };
        aim.yaw = f64::from(left).rem_euclid(360.0);
        aim.pitch = aim.limits.hold_degrees(f64::from(up));
        true
    }

    /// The same looks for somebody new, who has turned none of them.
    pub(crate) fn at_rest(&self) -> Self {
        let looks = self.0.iter().map(|aim| Turned {
            key: aim.key.clone(),
            yaw: 0.0,
            pitch: aim.limits.hold_degrees(0.0),
            ..*aim
        });
        Self(looks.collect())
    }

    /// Carry on from where another build of the same maps was looking.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(crate) fn carry_on(&mut self, from: &Self) {
        for aim in &mut self.0 {
            if let Some(last) = from.find(aim.map, aim.field) {
                aim.yaw = last.yaw;
                aim.pitch = aim.limits.hold_degrees(last.pitch);
            }
        }
    }

    fn find(&self, map: &str, field: &str) -> Option<&Turned> {
        self.0
            .iter()
            .find(|aim| aim.field == field && aim.map == map)
    }

    pub(super) fn value(&self, map: &str, field: &str) -> Option<Aim> {
        self.find(map, field).map(Turned::value)
    }

    /// Turn every active aim bound to this source, by degrees to the right and up.
    pub(super) fn turn(
        &mut self,
        source: LookSource,
        [right, up]: [f64; 2],
        context: InputContext,
        remap: &Remap,
    ) {
        if !(right.is_finite() && up.is_finite()) {
            return;
        }
        for aim in &mut self.0 {
            if !aim.active(context) || !aim.reads(source, remap) {
                continue;
            }
            let (scale, invert_x, invert_y) =
                remap.look(&aim.key).map_or((1.0, false, false), |look| {
                    (look.sensitivity, look.invert_x, look.invert_y)
                });
            let signed = |by: f64, inverted: bool| if inverted { -by } else { by } * scale;
            // A positive yaw turns left, so a push to the right takes it down.
            aim.yaw = (aim.yaw - signed(right, invert_x)).rem_euclid(360.0);
            aim.pitch = aim.limits.hold_degrees(aim.pitch + signed(up, invert_y));
        }
    }

    pub(super) fn turn_mouse(&mut self, [dx, dy]: [f32; 2], context: InputContext, remap: &Remap) {
        let by = [f64::from(dx), -f64::from(dy)].map(|counts| counts * MOUSE_DEGREES);
        self.turn(LookSource::Mouse, by, context, remap);
    }

    /// Turn by each stick held over for `dt` seconds. The push, past the dead zone, is squared: half
    /// way over turns at a quarter of the rate, which leaves room for a small correction.
    pub(super) fn turn_sticks(
        &mut self,
        axes: &[f32; 6],
        dt: f32,
        context: InputContext,
        remap: &Remap,
    ) {
        if self.0.is_empty() || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        for (source, stick) in [(LookSource::LeftStick, 0), (LookSource::RightStick, 2)] {
            let push = [axes[stick], axes[stick + 1]].map(f64::from);
            let length = push[0].hypot(push[1]);
            if length > 0.0 {
                let by = [0, 1]
                    .map(|axis| push[axis] * length.min(1.0) * STICK_DEGREES[axis] * f64::from(dt));
                self.turn(source, by, context, remap);
            }
        }
    }

    /// Whether an aim in this context turns with the mouse: a view that holds the pointer.
    pub(super) fn holds_mouse(&self, context: InputContext, remap: &Remap) -> bool {
        self.0
            .iter()
            .any(|aim| aim.active(context) && aim.reads(LookSource::Mouse, remap))
    }
}

pub(crate) use crate::input::device::LiveLook;
