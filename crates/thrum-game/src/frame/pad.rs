//! Gamepads: the pad a screen reads, a player's own bindings and look settings, and rumble.

use super::input::{Look, ScreenActions, ScreenInput};
use crate::{Action, Aim};

pub(super) mod state;
#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(crate) use crate::input::remap::clear_pulses;
pub(crate) use crate::input::remap::{LookSetting, take_rumble};
pub(crate) use crate::input::{
    bindings::field_key,
    device::field_of,
    pad::{AXES, PadIntent, source_device, source_label},
};
pub use crate::input::{
    bindings::{Device, FieldBinding},
    pad::{Binding, Pad, PadId, PadReading, RumblePulse},
};

/// A player's bindings on this screen: what remaps an action, what a prompt shows, and how a look turns.
///
/// A remap screen listens for the next key or pad button and binds it. The bindings and the look
/// settings are this machine's, kept across a restart with its settings, and never travel.
///
/// ```
/// use thrum::prelude::*;
/// #[derive(Actions)]
/// pub struct Walk {
///     #[bind(Key::Space, Pad::SOUTH)] pub jump: Button,
///     #[bind(Mouse::look_x(), Pad::RIGHT_STICK_X)] pub look: Heading,
/// }
/// fn remap(mut bindings: Bindings<'_>) {
///     if let Some(input) = bindings.listen() { bindings.rebind(Walk::JUMP, input); }
///     bindings.sensitivity(Walk::LOOK, 1.4);
///     bindings.invert_x(Walk::LOOK, true);
/// }
/// ```
pub struct Bindings<'a> {
    choices: &'a super::choices::ChoiceDraft,
    input: &'a ScreenInput,
    halves: bool,
}

impl Bindings<'_> {
    /// The key or pad button the player pressed in this frame, for a remap screen that is listening.
    ///
    /// ```
    /// fn heard(mut bindings: thrum::Bindings) -> Option<thrum::Binding> { bindings.listen() }
    /// ```
    pub fn listen(&mut self) -> Option<Binding> {
        self.input.pressed_this_frame()
    }

    /// Bind an action to a key or a pad button in place of its bindings from the same device.
    ///
    /// An `Aim` takes `Pad::LEFT_STICK` or `Pad::RIGHT_STICK`, and keeps its bindings for any other input.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Key::Space, Pad::SOUTH)] pub jump: Button }
    /// fn remap(mut bindings: Bindings) { bindings.rebind(Walk::JUMP, Pad::NORTH); }
    /// ```
    pub fn rebind<A: ScreenActions, T>(&mut self, action: Action<A, T>, input: impl Into<Binding>) {
        let input = input.into();
        let Some(field) = field_of(action) else {
            return;
        };
        // Only a stick can stand in for an aim's devices; a key would leave it with nothing to turn it.
        // Nor does a key or a button make a zoom go both ways.
        if field.zoom.is_some() {
            return;
        }
        if field.aim.is_some() && !matches!(input, Binding::Pad(Pad::LEFT_STICK | Pad::RIGHT_STICK))
        {
            return;
        }
        let key = field_key(crate::names::registered::<A>(), field.name);
        let mut remap = self.choices.controls(self.input);
        remap.bind(key, field, (input.device(), input.source()), self.halves);
    }

    /// Return every action and look setting to the game's defaults.
    ///
    /// ```
    /// fn defaults(mut bindings: thrum::Bindings) { bindings.reset(); }
    /// ```
    pub fn reset(&mut self) {
        self.choices.controls(self.input).reset();
    }

    /// The key or pad button an action shows in a prompt, for the device the player last used.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Key::Space, Pad::SOUTH)] pub jump: Button }
    /// fn hint(bindings: Bindings) -> String { bindings.prompt(Walk::JUMP) }
    /// ```
    #[must_use]
    pub fn prompt<A: ScreenActions, T>(&self, action: Action<A, T>) -> String {
        self.input.prompt(action).0
    }

    /// Scale how far a look action turns for the same movement of the mouse, a stick or a drag.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Mouse::look_x())] pub look: Heading }
    /// fn faster(mut bindings: Bindings) { bindings.sensitivity(Walk::LOOK, 1.4); }
    /// ```
    pub fn sensitivity<A: ScreenActions, T: Look>(&mut self, action: Action<A, T>, scale: f32) {
        if !scale.is_finite() || scale <= 0.0 {
            return;
        }
        self.look(action, |look| look.sensitivity = f64::from(scale));
    }

    /// Turn a look action the other way for the same movement.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Mouse::look_x())] pub look: Heading }
    /// fn inverted(mut bindings: Bindings) { bindings.invert_x(Walk::LOOK, true); }
    /// ```
    pub fn invert_x<A: ScreenActions, T: Look>(&mut self, action: Action<A, T>, inverted: bool) {
        self.look(action, |look| look.invert_x = inverted);
    }

    /// Look down for a push up, and up for a push down.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Mouse::look(), Pad::RIGHT_STICK)] pub look: Aim }
    /// fn inverted(mut bindings: Bindings) { bindings.invert_y(Walk::LOOK, true); }
    /// ```
    pub fn invert_y<A: ScreenActions>(&mut self, action: Action<A, Aim>, inverted: bool) {
        self.look(action, |look| look.invert_y = inverted);
    }

    /// The look action's sensitivity, 1 unless the player changed it.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Mouse::look_x())] pub look: Heading }
    /// fn scale(bindings: Bindings) -> f32 { bindings.sensitivity_of(Walk::LOOK) }
    /// ```
    #[must_use]
    #[expect(
        clippy::cast_possible_truncation,
        reason = "sensitivity is set from an f32 and kept as f64 only for integration"
    )]
    pub fn sensitivity_of<A: ScreenActions, T: Look>(&self, action: Action<A, T>) -> f32 {
        self.setting(action)
            .map_or(1.0, |look| look.sensitivity as f32)
    }

    /// Whether the look action turns the other way.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Mouse::look_x())] pub look: Heading }
    /// fn inverted(bindings: Bindings) -> bool { bindings.inverted_x(Walk::LOOK) }
    /// ```
    #[must_use]
    pub fn inverted_x<A: ScreenActions, T: Look>(&self, action: Action<A, T>) -> bool {
        self.setting(action).is_some_and(|look| look.invert_x)
    }

    /// Whether the look action's pitch is turned the other way.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Actions)] pub struct Walk { #[bind(Mouse::look(), Pad::RIGHT_STICK)] pub look: Aim }
    /// fn inverted(bindings: Bindings) -> bool { bindings.inverted_y(Walk::LOOK) }
    /// ```
    #[must_use]
    pub fn inverted_y<A: ScreenActions>(&self, action: Action<A, Aim>) -> bool {
        self.setting(action).is_some_and(|look| look.invert_y)
    }

    fn setting<A: ScreenActions, T: Look>(&self, action: Action<A, T>) -> Option<LookSetting> {
        let field = field_of(action)?;
        self.input
            .remap
            .borrow()
            .look(&field_key(crate::names::registered::<A>(), field.name))
            .cloned()
    }

    fn look<A: ScreenActions, T: Look>(
        &mut self,
        action: Action<A, T>,
        edit: impl FnOnce(&mut LookSetting),
    ) {
        if let Some(field) = field_of(action) {
            let key = field_key(crate::names::registered::<A>(), field.name);
            self.input
                .set_look(self.choices, &key, field.bindings, edit);
        }
    }
}

impl ScreenInput {
    /// Change how one look turns for this player.
    pub(super) fn set_look(
        &self,
        choices: &super::choices::ChoiceDraft,
        key: &str,
        bindings: &[&str],
        edit: impl FnOnce(&mut LookSetting),
    ) {
        // Continue from the heading the player sees now, so a change turns only what moves after it.
        let (now, raw) = self.heading_parts(key, bindings);
        let mut remap = choices.controls(self);
        let mut look = remap.look(key).cloned().unwrap_or(LookSetting {
            field: key.to_owned(),
            sensitivity: 1.0,
            invert_x: false,
            invert_y: false,
            base: None,
        });
        let before = look.clone();
        edit(&mut look);
        if look == before && look.base.is_some() {
            return;
        }
        look.base = Some((now, raw));
        remap.looks.retain(|other| other.field != key);
        remap.looks.push(look);
        remap.changed = true;
    }
}

impl<'a> Bindings<'a> {
    pub(super) fn new(
        input: &'a ScreenInput,
        halves: bool,
        choices: &'a super::choices::ChoiceDraft,
    ) -> Self {
        Self {
            choices,
            input,
            halves,
        }
    }
}

/// Rumble on a player's pad. A pulse is nothing where no pad is connected.
///
/// ```
/// fn landed(mut rumble: thrum::Rumble) { rumble.pulse(0.6, 0.15); }
/// ```
pub struct Rumble<'a> {
    choices: &'a super::choices::ChoiceDraft,
    input: &'a ScreenInput,
    first: crate::Player,
    /// Whose pad it is, or nobody who plays at this machine.
    of: Option<&'a ScreenInput>,
}

impl Rumble<'_> {
    /// The rumble of one player's pad, for a picture that several people share. For somebody who
    /// plays at another machine it does nothing.
    ///
    /// ```
    /// use thrum::prelude::*;
    /// #[derive(Event)] struct Hit { player: Player }
    /// fn hits(hits: Events<Hit>, mut rumble: Rumble) {
    ///     for hit in hits.read() { rumble.of(hit.player).pulse(0.8, 0.2); }
    /// }
    /// ```
    #[must_use]
    pub fn of(&mut self, player: crate::Player) -> Rumble<'_> {
        Rumble {
            of: self.input.hands_of(self.first, player),
            ..*self
        }
    }

    /// Send a pulse of a strength from 0 to 1 for some seconds to the pad.
    ///
    /// ```
    /// fn bump(mut rumble: thrum::Rumble) { rumble.pulse(0.6, 0.15); }
    /// ```
    pub fn pulse(&mut self, strength: f32, seconds: f32) {
        let Some(input) = self.of else { return };
        if !input.pad.connected()
            || !strength.is_finite()
            || !seconds.is_finite()
            || strength <= 0.0
            || seconds <= 0.0
        {
            return;
        }
        self.choices.pads(self.input);
        input.remap.borrow_mut().rumble.push(RumblePulse {
            strength: strength.min(1.0),
            seconds: seconds.min(5.0),
        });
    }

    /// Whether the player's pad will feel a pulse.
    ///
    /// ```
    /// fn felt(rumble: thrum::Rumble) -> bool { rumble.connected() }
    /// ```
    #[must_use]
    pub fn connected(&self) -> bool {
        self.of.is_some_and(|input| input.pad.connected())
    }
}

impl<'a> Rumble<'a> {
    pub(super) fn new(
        input: &'a ScreenInput,
        first: crate::Player,
        choices: &'a super::choices::ChoiceDraft,
    ) -> Self {
        Self {
            choices,
            input,
            first,
            of: Some(input),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::frame::{
        input::{axis_keys, stick_keys},
        touch::{is_touch_call, parse_button_label},
    };
    use crate::{Key, Pad};

    /// The derive refuses a source that is not in its table, so the table holds what the screen reads: no
    /// more, and for the keys and pad controls no less.
    #[test]
    fn the_sources_a_binding_can_name_are_the_ones_the_screen_reads() {
        let families: &[(&str, &[&str])] = &thrum_derive::input_sources!();
        for &(family, names) in families {
            for &name in names {
                let source = format!("{family}::{name}");
                let known = match family {
                    "Key" => Key::named(name).is_some(),
                    "Pad" => Pad::parse(&source).is_some(),
                    "Keys" => axis_keys(&source).is_some() || stick_keys(&source).is_some(),
                    "Mouse" | "Pointer" => [
                        "LEFT",
                        "RIGHT",
                        "MIDDLE",
                        "WHEEL_UP",
                        "WHEEL_DOWN",
                        "look_x()",
                        "look()",
                        "wheel()",
                        "LOOK",
                    ]
                    .contains(&name),
                    "Touch" => {
                        parse_button_label(&source).is_some()
                            || name
                                .split_once('(')
                                .is_some_and(|(call, _)| is_touch_call(&source, call))
                    }
                    _ => false,
                };
                assert!(known, "{source}");
            }
            let count = names.len();
            match family {
                "Key" => assert_eq!(count, Key::COUNT),
                "Pad" => assert_eq!(count, Pad::ALL.len()),
                _ => {}
            }
        }
    }
}
