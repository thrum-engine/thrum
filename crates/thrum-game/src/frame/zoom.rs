//! Each `Zoom` this screen's player changes, kept between ticks and ahead of them.

use crate::{
    Key, Zoom,
    input::{
        bindings::{ActionMap, InputContext, WHEEL},
        keys::axis_keys,
        pad::Pad,
        remap::Remap,
        zoom::ZoomLimits,
    },
    num,
};

/// How far a wheel turns for one step in or out, in points of what it scrolls. A trackpad goes there by
/// degrees, and a wheel in one notch or, in some browsers, two and a half.
pub(crate) const NOTCH: f64 = 40.0;
/// How much larger one notch makes things: seven of them double them.
const STEP: f64 = 1.1;
/// How much larger a key or a stick held all the way over makes things in a second.
const HELD: f64 = 2.0;

pub(super) const PINCH: &str = "Touch::pinch()";
/// What a pinch on a trackpad changes. Whoever follows the wheel means this too, as a page does.
pub(super) const PINCHED: [&str; 2] = [WHEEL, PINCH];

struct Zoomed {
    map: &'static str,
    field: &'static str,
    /// The field's name in the player's bindings.
    key: String,
    context: Option<InputContext>,
    limits: ZoomLimits,
    bindings: &'static [&'static str],
    times: f64,
}

impl Zoomed {
    /// A remap replaces the whole list, including when it is empty.
    fn sources<'a>(&self, remap: &'a Remap) -> impl Iterator<Item = &'a str> {
        let chosen = remap.binding(&self.key);
        let declared = if chosen.is_some() {
            &[][..]
        } else {
            self.bindings
        };
        declared
            .iter()
            .copied()
            .chain(chosen.unwrap_or_default().iter().map(String::as_str))
    }
}

/// The zooms of every action map this screen samples.
#[derive(Default)]
pub(crate) struct Zooms {
    zooms: Vec<Zoomed>,
    /// What a trackpad has scrolled towards the next press of a `Mouse::WHEEL_UP` or `WHEEL_DOWN`.
    towards: f64,
}

impl Zooms {
    /// Start keeping the zooms of these maps. A map already kept stays where it is.
    pub(crate) fn watch(&mut self, maps: impl Iterator<Item = ActionMap>) {
        for map in maps {
            for field in map.fields {
                let Some(limits) = field.zoom else { continue };
                if self.find(map.name, field.name).is_none() {
                    self.zooms.push(Zoomed {
                        map: map.name,
                        field: field.name,
                        key: map.key(field),
                        context: map.context,
                        limits,
                        bindings: field.bindings,
                        times: limits.hold(1.0),
                    });
                }
            }
        }
    }

    /// The same zooms for somebody new, who has changed none of them.
    pub(crate) fn at_rest(&self) -> Self {
        let zooms = self.zooms.iter().map(|zoom| Zoomed {
            key: zoom.key.clone(),
            times: zoom.limits.hold(1.0),
            ..*zoom
        });
        Self {
            zooms: zooms.collect(),
            towards: 0.0,
        }
    }

    /// Carry on from where another build of the same maps was.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(crate) fn carry_on(&mut self, from: &Self) {
        for zoom in &mut self.zooms {
            if let Some(last) = from.find(zoom.map, zoom.field) {
                zoom.times = zoom.limits.hold(last.times);
            }
        }
    }

    fn find(&self, map: &str, field: &str) -> Option<&Zoomed> {
        self.zooms
            .iter()
            .find(|zoom| zoom.field == field && zoom.map == map)
    }

    pub(crate) fn value(&self, map: &str, field: &str) -> Option<Zoom> {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a zoom within its limits is kept as an f32"
        )]
        self.find(map, field)
            .map(|zoom| Zoom::of(num(zoom.times as f32)))
    }

    /// Make every active zoom larger by what its sources say together, or smaller below 1.
    fn change(&mut self, context: InputContext, by: impl Fn(&Zoomed) -> f64) {
        for zoom in &mut self.zooms {
            if zoom.context.is_none_or(|own| own == context) {
                let by = by(zoom);
                if by.is_finite() && by > 0.0 {
                    zoom.times = zoom.limits.hold(zoom.times * by);
                }
            }
        }
    }

    /// The wheel also presses a button at each whole notch. A long event
    /// presses once and changing direction drops the old partial notch.
    pub(super) fn wheel(&mut self, context: InputContext, remap: &Remap, up: f64) -> Option<Key> {
        let larger = STEP.powf(up / NOTCH);
        self.change(context, |zoom| {
            if zoom.sources(remap).any(|source| source == WHEEL) {
                larger
            } else {
                1.0
            }
        });
        self.towards = if self.towards * up < 0.0 {
            up
        } else {
            self.towards + up
        };
        if self.towards.abs() < NOTCH {
            return None;
        }
        self.towards = 0.0;
        Some(if up > 0.0 {
            Key::WheelUp
        } else {
            Key::WheelDown
        })
    }

    pub(super) fn pinch(
        &mut self,
        context: InputContext,
        remap: &Remap,
        times: f64,
        accepted: &[&str],
    ) {
        self.change(context, |zoom| {
            if zoom.sources(remap).any(|source| accepted.contains(&source)) {
                times
            } else {
                1.0
            }
        });
    }

    /// Let the keys and sticks that are held change each zoom for the picture's elapsed time.
    pub(super) fn hold(
        &mut self,
        dt: f32,
        context: InputContext,
        remap: &Remap,
        pad: &super::pad::state::PadState,
        held: impl Fn(Key) -> bool,
    ) {
        if self.zooms.is_empty() || !dt.is_finite() || dt <= 0.0 {
            return;
        }
        self.change(context, |zoom| {
            let pushed: f64 = zoom
                .sources(remap)
                .map(|source| Self::pushed(source, pad, &held))
                .sum();
            HELD.powf(pushed.clamp(-1.0, 1.0) * f64::from(dt))
        });
    }

    /// How far the pair of keys or the axis of a pad that a binding names is held over.
    fn pushed(
        binding: &str,
        pad_state: &super::pad::state::PadState,
        held: &impl Fn(Key) -> bool,
    ) -> f64 {
        if let Some(pad) = Pad::parse(binding) {
            return f64::from(match pad.name() {
                "DPAD_X" => pad_state.dpad()[0],
                "DPAD_Y" => pad_state.dpad()[1],
                _ => pad.axis().map_or(0.0, |axis| pad_state.axis(axis)),
            });
        }
        axis_keys(binding).map_or(0.0, |[less, more]| {
            let held = |name| Key::named(name).is_some_and(held);
            f64::from(u8::from(held(more))) - f64::from(u8::from(held(less)))
        })
    }
}
