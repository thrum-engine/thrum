use std::ops::Deref;

pub(crate) use crate::input::keys::{axis_keys, button_key, stick_keys};
use crate::{Aim, Angle, Axis, Button, Heading, Key, Num, Pull, Stick};

use super::{
    actions::ActionMap,
    aim::{Aims, LookSource},
};

pub use crate::input::bindings::InputContext;
#[cfg(not(thrum_flat))]
pub(crate) use crate::input::device::ViewTurn;

#[expect(
    clippy::struct_excessive_bools,
    reason = "each says one thing about the button, and they change apart"
)]
#[derive(Clone, Copy, Default)]
struct KeyState {
    held: bool,
    epoch: u64,
    shared: bool,
    frames: usize,
    context_frames: usize,
    shared_frames: usize,
    ticks: usize,
    released: bool,
    /// Whether its last press put it on, for a player who presses once in place of holding.
    latched: bool,
}

impl KeyState {
    /// This key together with the same one of somebody else.
    fn with(mut self, other: Self) -> Self {
        self.held |= other.held;
        self.frames = self.frames.saturating_add(other.frames);
        self.ticks = self.ticks.saturating_add(other.ticks);
        self.released |= other.released;
        self.latched |= other.latched;
        self
    }
}

/// A captured pointer's transition requested by the active context.
///
/// ```
/// let request = thrum::PointerCapture::Release;
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PointerCapture {
    /// Capture on the next gesture if the platform needs one.
    ///
    /// ```
    /// let request = thrum::PointerCapture::Acquire;
    /// ```
    Acquire,
    /// Return the pointer to ordinary movement.
    ///
    /// ```
    /// let request = thrum::PointerCapture::Release;
    /// ```
    Release,
}

/// The keys and pad buttons that the last picture's local actions read, for what explains a press.
#[cfg(feature = "dev")]
#[derive(Default)]
pub(crate) struct ScreenReads {
    keys: std::cell::Cell<u128>,
    buttons: std::cell::Cell<u16>,
}

#[cfg(feature = "dev")]
const _: () = assert!(Key::COUNT <= 128, "one bit for each key");

#[cfg(feature = "dev")]
impl ScreenReads {
    pub(crate) fn clear(&self) {
        self.keys.set(0);
        self.buttons.set(0);
    }

    fn note_key(&self, key: Key) {
        self.keys.set(self.keys.get() | 1 << key as usize);
    }

    /// A pad control read as a button, an axis or a stick.
    fn note_pad(&self, pad: super::pad::Pad) {
        for (bit, button) in super::pad::BUTTONS.into_iter().enumerate() {
            let part = match pad.name() {
                "DPAD" => button.name().starts_with("DPAD"),
                "DPAD_X" => matches!(button.name(), "DPAD_LEFT" | "DPAD_RIGHT"),
                "DPAD_Y" => matches!(button.name(), "DPAD_UP" | "DPAD_DOWN"),
                _ => button == pad,
            };
            self.buttons
                .set(self.buttons.get() | u16::from(part) << bit);
        }
    }

    /// Whether a local action read this key.
    #[cfg(thrum_ui)]
    pub(crate) fn key(&self, name: &str) -> bool {
        Key::named(name).is_some_and(|key| self.keys.get() & 1 << key as usize != 0)
    }

    /// Whether a local action read one of these pad buttons, a bit for each.
    #[cfg(thrum_ui)]
    pub(crate) fn buttons(&self, pressed: u16) -> bool {
        self.buttons.get() & pressed != 0
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "pause, capture and the player's own release of the pointer change independently"
)]
pub(crate) struct ScreenInput {
    keys: [KeyState; Key::COUNT],
    pad_buttons: [KeyState; super::pad::BUTTONS.len()],
    pub(crate) pad: super::pad::PadState,
    pub(crate) device: super::pad::Device,
    pub(crate) remap: std::cell::RefCell<super::pad::Remap>,
    /// Mouse and touch look in degrees, unwrapped, for headings with their own settings.
    look_raw: f64,
    pub(crate) aims: Aims,
    pub(crate) zooms: super::zoom::Zooms,
    /// Every action map the game reads, for the menu that lists them.
    pub(crate) maps: Vec<ActionMap>,
    /// Whether the player presses once where the game's own way is to hold.
    pub(crate) press_once: bool,
    pub(crate) touch: super::touch::TouchState,
    pub(crate) physical: bool,
    /// Where the scene has every player start to look.
    first_look: Option<FirstLook>,
    /// How far a [`Heading`] of a map stands from what its devices have turned, in degrees.
    turned_headings: Vec<(&'static str, &'static str, f64)>,
    /// Whether the scene has turned a look, which rules hear of though nobody touched a device yet.
    pub(crate) aimed: bool,
    /// Whether the camera has the view for a while, and no hand turns a look.
    pub(crate) looks_held: bool,
    pub(crate) context: InputContext,
    epoch: u64,
    paused: bool,
    captured: bool,
    /// Whether Escape gave the pointer back while an aim held it, until a click takes it again.
    freed: bool,
    /// Whether the player took the pointer back since the last picture while the game wanted it: a
    /// browser does so on Escape and does not say which key it was.
    pub(crate) let_go: bool,
    heading: Angle,
    pub(crate) position: [f32; 2],
    #[cfg(feature = "dev")]
    pub(crate) reads: ScreenReads,
    /// The hands of everybody else who shares this picture, in the order they sat down. What this
    /// screen does to its own devices, such as opening a menu over play, it does to theirs.
    pub(crate) friends: Vec<Friend>,
}

pub(crate) use crate::input::device::FirstLook;

/// Somebody else who plays in this picture, with devices of their own.
pub(crate) struct Friend {
    pub(crate) player: crate::Player,
    pub(crate) input: ScreenInput,
}

/// The buttons of one person with what went down or up since the last picture.
pub(crate) struct Pressed {
    keys: [KeyState; Key::COUNT],
    pad_buttons: [KeyState; super::pad::BUTTONS.len()],
    touch: (
        Vec<super::touch::TouchButtonState>,
        super::touch::TouchButtonState,
    ),
    let_go: bool,
}

impl Default for ScreenInput {
    fn default() -> Self {
        Self {
            keys: [KeyState::default(); Key::COUNT],
            pad_buttons: [KeyState::default(); super::pad::BUTTONS.len()],
            pad: super::pad::PadState::default(),
            device: if cfg!(target_os = "ios") {
                super::pad::Device::Touch
            } else {
                super::pad::Device::Keys
            },
            remap: std::cell::RefCell::default(),
            look_raw: 0.0,
            aims: Aims::default(),
            zooms: super::zoom::Zooms::default(),
            maps: Vec::new(),
            press_once: false,
            touch: super::touch::TouchState::default(),
            physical: false,
            first_look: None,
            turned_headings: Vec::new(),
            aimed: false,
            looks_held: false,
            context: InputContext::PLAY,
            epoch: 0,
            paused: false,
            captured: false,
            freed: false,
            let_go: false,
            heading: Angle::ZERO,
            position: [0.0; 2],
            #[cfg(feature = "dev")]
            reads: ScreenReads::default(),
            friends: Vec::new(),
        }
    }
}

impl ScreenInput {
    /// New hands for somebody who sits down at this screen.
    pub(crate) fn for_a_friend(&self) -> Self {
        let mut hands = Self {
            context: self.context,
            paused: self.paused,
            aims: self.aims.at_rest(),
            zooms: self.zooms.at_rest(),
            remap: std::cell::RefCell::new(self.remap.borrow().shared()),
            press_once: self.press_once,
            ..Self::default()
        };
        hands.look_first(self.first_look);
        hands
    }

    /// A scene begins, and says where its players start to look or nothing of it.
    pub(crate) fn begin_scene(&mut self, first_look: Option<FirstLook>) {
        self.hold_looks(false);
        self.look_first(first_look);
        for friend in &mut self.friends {
            friend.input.look_first(first_look);
        }
    }

    /// Whether a camera shows something else, so that no hand here turns a look.
    pub(crate) fn hold_looks(&mut self, held: bool) {
        self.looks_held = held;
        for friend in &mut self.friends {
            friend.input.looks_held = held;
        }
    }

    fn look_first(&mut self, first_look: Option<FirstLook>) {
        self.first_look = first_look;
        let Some(FirstLook { look, degrees }) = first_look else {
            return;
        };
        self.aimed = true;
        if self.aims.begin(look.map, look.field, degrees) {
            return;
        }
        // A heading is counted by everything that turns it, so it keeps how far it is from there.
        let now = look.on_device(self).yaw.signed_turns().float();
        let left = f64::from(degrees[0]) - f64::from(now) * 360.0;
        let known = self.turned_headings.iter_mut();
        let known = known
            .into_iter()
            .find(|(map, field, _)| (*map, *field) == (look.map, look.field));
        match known {
            Some((_, _, right)) => *right -= left,
            None => self.turned_headings.push((look.map, look.field, -left)),
        }
    }

    /// Go on looking where the last build's player looked. Their devices say nothing until touched.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(crate) fn carry_looks(&mut self, from: &Self) {
        self.aims.carry_on(&from.aims);
        self.zooms.carry_on(&from.zooms);
        self.turned_headings.clone_from(&from.turned_headings);
        (self.look_raw, self.heading) = (from.look_raw, from.heading);
        self.aimed = false;
    }

    /// The devices of the first person here, or of a friend by their place in the list of people.
    pub(crate) fn at(&mut self, place: usize) -> &mut Self {
        match place.checked_sub(1) {
            None => self,
            Some(friend) => &mut self.friends[friend].input,
        }
    }

    /// The first person goes home, and the next has this screen: its mouse, its touches and the
    /// controls that this machine keeps.
    pub(crate) fn pass_on(&mut self) -> crate::Player {
        let mut next = self.friends.remove(0);
        next.input.friends = std::mem::take(&mut self.friends);
        std::mem::swap(&mut next.input.remap, &mut self.remap);
        std::mem::swap(&mut next.input.touch, &mut self.touch);
        std::mem::swap(&mut next.input.maps, &mut self.maps);
        next.input.position = self.position;
        (next.input.captured, next.input.freed) = (self.captured, self.freed);
        *self = next.input;
        next.player
    }

    /// The devices of somebody who plays in this picture. `first` has the screen's own.
    pub(crate) fn hands_of(&self, first: crate::Player, player: crate::Player) -> Option<&Self> {
        if player == first {
            return Some(self);
        }
        let friend = self.friends.iter().find(|friend| friend.player == player);
        friend.map(|friend| &friend.input)
    }

    /// Whether the devices of anybody who plays in this picture have something to say. They have
    /// not yet in a build that a saved edit has just made.
    pub(crate) fn anybody_played(&self) -> bool {
        self.speaks() || self.friends.iter().any(|friend| friend.input.speaks())
    }

    /// Whether this person's devices have anything to say to the rules.
    pub(crate) const fn speaks(&self) -> bool {
        self.physical || self.aimed
    }

    pub(crate) fn key(&mut self, key: Key, pressed: bool) -> bool {
        self.physical = true;
        if pressed {
            self.device = super::pad::Device::Keys;
            // The click that takes the pointer back is not also a shot. A browser frees and takes
            // the pointer itself.
            if self.freed && key.is_mouse() {
                self.freed = false;
                return false;
            }
            self.freed |= key == Key::Escape
                && self.captured
                && self.aim_holds_mouse()
                && !cfg!(target_arch = "wasm32");
        }
        let accepts_press = self.accepts_play_presses();
        transition(
            &mut self.keys[key as usize],
            pressed,
            self.epoch,
            accepts_press,
        )
    }

    /// Take a shell's reading of the pad. Returns the menu intents its new presses and releases make.
    pub(crate) fn pad(
        &mut self,
        reading: super::pad::PadReading,
    ) -> smallvec::SmallVec<[(super::pad::PadIntent, bool); 4]> {
        self.pad.raw = reading;
        let reading = reading.conditioned();
        let before = self.pad.reading;
        self.pad.reading = reading;
        let mut intents = smallvec::SmallVec::new();
        let accepts_press = self.accepts_play_presses();
        let mut pressed = false;
        for (button, entry) in self.pad_buttons.iter_mut().enumerate() {
            let held = reading.held(button);
            if held != before.held(button) {
                self.physical = true;
                let down = transition(entry, held, self.epoch, accepts_press);
                pressed |= down;
                if let Some(intent) = super::pad::button_intent(button) {
                    intents.push((intent, held));
                }
            }
        }
        let (released, now) = self.pad.stick_direction();
        if let Some(intent) = released {
            intents.push((intent, false));
        }
        if let Some(intent) = now {
            intents.push((intent, true));
        }
        // Any change of a connected pad is player input; only a press or a full push switches
        // the device, so a drifting stick inside its dead zone does not take the prompts.
        if reading != before {
            self.physical = true;
        }
        if pressed || (self.pad.pushed() && reading != before) {
            self.device = super::pad::Device::Pad;
        }
        intents
    }

    /// Turn the look of each stick for the frame's elapsed time.
    pub(crate) fn turn_sticks(&mut self, dt: f32) {
        if !self.looks_held {
            self.pad.turn(dt);
            self.aims.turn_sticks(
                &self.pad.reading.axes,
                dt,
                self.context,
                &self.remap.borrow(),
            );
        }
        self.zooms
            .hold(dt, self.context, &self.remap.borrow(), &self.pad, |key| {
                let state = self.keys[key as usize];
                state.held && state.epoch == self.epoch
            });
        for friend in &mut self.friends {
            friend.input.turn_sticks(dt);
        }
    }

    /// Whether the game reads the wheel where the player is now, to zoom or as a button.
    #[cfg(any(test, all(target_arch = "wasm32", thrum_ui)))]
    pub(crate) fn takes_wheel(&self) -> bool {
        self.reads(&[
            crate::input::bindings::WHEEL,
            "Mouse::WHEEL_UP",
            "Mouse::WHEEL_DOWN",
        ])
    }

    /// Whether a pinch changes something of the game where the player is now, as [`Self::pinch`] does.
    #[cfg(any(test, all(target_arch = "wasm32", thrum_ui)))]
    pub(crate) fn takes_pinch(&self) -> bool {
        self.reads(&super::zoom::PINCHED)
    }

    /// Whether an action that the player can use now is bound to one of these.
    #[cfg(any(test, all(target_arch = "wasm32", thrum_ui)))]
    fn reads(&self, any: &[&str]) -> bool {
        let remap = self.remap.borrow();
        self.maps.iter().any(|map| {
            map.context.is_none_or(|own| own == self.context)
                && map
                    .fields
                    .iter()
                    .any(|field| match remap.binding_for(map.name, field.name) {
                        Some(sources) => {
                            sources.iter().any(|source| any.contains(&source.as_str()))
                        }
                        None => field.bindings.iter().any(|source| any.contains(source)),
                    })
        })
    }

    /// A full wheel notch is a press on this screen as well as a change of zoom.
    pub(crate) fn wheel(&mut self, up: f64) {
        if !up.is_finite() || up == 0.0 {
            return;
        }
        self.physical = true;
        self.device = super::pad::Device::Keys;
        let button = self.zooms.wheel(self.context, &self.remap.borrow(), up);
        if let Some(key) = button {
            self.key(key, true);
            self.key(key, false);
        }
    }

    /// A trackpad pinch also applies to a zoom bound to the wheel.
    pub(crate) fn pinch(&mut self, times: f64) {
        self.physical = true;
        self.device = super::pad::Device::Keys;
        self.zooms.pinch(
            self.context,
            &self.remap.borrow(),
            times,
            &super::zoom::PINCHED,
        );
    }

    fn pinch_fingers(&mut self, times: f64) {
        self.zooms.pinch(
            self.context,
            &self.remap.borrow(),
            times,
            &[super::zoom::PINCH],
        );
    }

    /// Whether an aim in the active context turns with the mouse, from its raw movement.
    pub(crate) fn aim_holds_mouse(&self) -> bool {
        self.aims.holds_mouse(self.context, &self.remap.borrow())
    }

    /// Whether anybody at this screen pressed this key since the last picture, whatever the context
    /// is.
    pub(crate) fn went_down(&self, key: Key) -> bool {
        #[cfg(feature = "dev")]
        self.reads.note_key(key);
        self.everybody()
            .any(|one| one.keys[key as usize].frames != 0)
    }

    /// As [`Self::went_down`], for a button of the pad.
    pub(crate) fn pad_went_down(&self, pad: super::pad::Pad) -> bool {
        #[cfg(feature = "dev")]
        self.reads.note_pad(pad);
        pad.button().is_some_and(|button| {
            self.everybody()
                .any(|one| one.pad_buttons[button].frames != 0)
        })
    }

    /// The key or pad button that anybody at this screen newly pressed in this frame.
    pub(crate) fn pressed_this_frame(&self) -> Option<super::pad::Binding> {
        self.everybody().find_map(Self::own_press)
    }

    fn own_press(&self) -> Option<super::pad::Binding> {
        let pad = self
            .pad_buttons
            .iter()
            .position(|state| state.frames != 0)
            .map(|button| super::pad::Binding::Pad(super::pad::BUTTONS[button]));
        let key = || {
            self.keys
                .iter()
                .position(|state| state.frames != 0)
                .and_then(Key::from_index)
                .map(super::pad::Binding::Key)
        };
        match self.device {
            super::pad::Device::Pad => pad.or_else(key),
            _ => key().or(pad),
        }
    }

    /// The prompt text for an action, the device it is for, and the pad control it names.
    pub(crate) fn prompt_glyph<A: ScreenActions, T>(
        &self,
        action: crate::Action<A, T>,
    ) -> (String, super::pad::Device, Option<super::pad::Pad>) {
        let device = self.device;
        let Some(field) = super::pad::field_of(action) else {
            return (String::new(), device, None);
        };
        let key = super::pad::field_key(crate::names::registered::<A>(), field.name);
        let remap = self.remap.borrow();
        let owned: Vec<&str>;
        let sources: &[&str] = if let Some(sources) = remap.binding(&key) {
            owned = sources.iter().map(String::as_str).collect();
            &owned
        } else {
            field.bindings
        };
        let source = sources
            .iter()
            .find(|source| super::pad::source_device(source) == Some(device))
            .or_else(|| sources.first());
        let Some(source) = source else {
            return (String::new(), device, None);
        };
        let shown = super::pad::source_device(source).unwrap_or(device);
        (
            super::pad::source_label(source).unwrap_or_default(),
            shown,
            super::pad::Pad::parse(source),
        )
    }

    /// The prompt text for an action, and the device it is for.
    pub(crate) fn prompt<A: ScreenActions, T>(
        &self,
        action: crate::Action<A, T>,
    ) -> (String, super::pad::Device) {
        let (label, device, _) = self.prompt_glyph(action);
        (label, device)
    }

    /// A heading's value in degrees under its look setting, and the raw turn it reads.
    pub(crate) fn heading_parts(&self, field: &str, bindings: &[&str]) -> (f64, f64) {
        let (mouse, axes) = look_sources(bindings);
        let raw = self.raw_look(mouse, axes);
        let remap = self.remap.borrow();
        let degrees = match remap.look(field) {
            Some(look) => look_degrees(look, raw),
            None if axes == 0 && mouse => f64::from(self.heading.turns_f32()) * 360.0,
            None => raw,
        };
        (degrees, raw)
    }

    fn raw_look(&self, mouse: bool, axes: u8) -> f64 {
        let mut raw = if mouse { self.look_raw } else { 0.0 };
        for (axis, turned) in self.pad.turned.iter().enumerate() {
            if axes & (1 << axis) != 0 {
                raw += turned;
            }
        }
        raw
    }

    pub(crate) fn context_here(&mut self, context: InputContext) {
        if self.context != context {
            self.epoch = self.epoch.wrapping_add(1);
            // A menu that Escape opened gives the pointer back to the view when it closes.
            self.freed = false;
            self.context = context;
            for key in self.keys.iter_mut().chain(&mut self.pad_buttons) {
                key.context_frames = 0;
                key.shared_frames = 0;
                key.ticks = 0;
            }
            self.touch.context_changed();
        }
    }
    pub(crate) fn context(&mut self, context: InputContext) {
        self.context_here(context);
        for friend in &mut self.friends {
            friend.input.context(context);
        }
    }

    pub(crate) fn binding_epoch(&self, context: Option<InputContext>) -> Option<u64> {
        match context {
            None => Some(0),
            Some(context) if context == self.context => Some(self.epoch),
            Some(_) => None,
        }
    }

    pub(crate) const fn accepts_play_presses(&self) -> bool {
        !self.paused
    }

    pub(crate) fn paused_here(&mut self, paused: bool) {
        self.paused = paused;
    }
    pub(crate) fn paused(&mut self, paused: bool) {
        self.paused_here(paused);
        for friend in &mut self.friends {
            friend.input.paused(paused);
        }
    }

    /// The hands of everybody in this picture, the first player's first. A menu hears them all.
    pub(crate) fn everybody(&self) -> impl Iterator<Item = &Self> {
        std::iter::once(self).chain(self.friends.iter().map(|friend| &friend.input))
    }

    /// Say whether whoever plays here presses once where the game's own way is to hold.
    pub(crate) fn press_once(&mut self, once: bool) {
        self.press_once = once;
        for friend in &mut self.friends {
            friend.input.press_once = once;
        }
    }

    /// Put by what everybody pressed since the last picture, so that a function run now sees none of it.
    /// The next picture is to have it back.
    pub(crate) fn put_presses_by(&mut self) -> Vec<Pressed> {
        let friends = self.friends.iter().map(|friend| &friend.input);
        let pressed = std::iter::once(&*self).chain(friends).map(|one| Pressed {
            keys: one.keys,
            pad_buttons: one.pad_buttons,
            touch: one.touch.pressed(),
            let_go: one.let_go,
        });
        let pressed = pressed.collect();
        self.finish_frame();
        pressed
    }

    /// Have everybody's presses back as they were put by.
    pub(crate) fn give_presses_back(&mut self, mut pressed: Vec<Pressed>) {
        let friends = pressed.split_off(1);
        let own = pressed.pop().expect("the screen's own player");
        self.take_back(own);
        for (friend, own) in self.friends.iter_mut().zip(friends) {
            friend.input.take_back(own);
        }
    }

    fn take_back(&mut self, pressed: Pressed) {
        self.keys = pressed.keys;
        self.pad_buttons = pressed.pad_buttons;
        self.touch.take_back(pressed.touch);
        self.let_go = pressed.let_go;
    }

    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn moving(&self) -> bool {
        self.keys
            .iter()
            .chain(&self.pad_buttons)
            .any(|key| key.held || key.frames > 0 || key.released)
            || self.pad.reading.axes.iter().any(|axis| axis.abs() > 0.)
            || self.touch.stick.is_some()
            || self.touch.tap.held
            || self.touch.buttons.iter().any(|button| button.held)
            || self.friends.iter().any(|friend| friend.input.moving())
    }

    pub(crate) fn finish_frame(&mut self) {
        for key in self.keys.iter_mut().chain(&mut self.pad_buttons) {
            key.frames = 0;
            key.context_frames = 0;
            key.shared_frames = 0;
            key.released = false;
        }
        self.let_go = false;
        self.touch.finish_frame();
        for friend in &mut self.friends {
            friend.input.finish_frame();
        }
    }

    pub(crate) fn finish_tick(&mut self) {
        for key in self.keys.iter_mut().chain(&mut self.pad_buttons) {
            key.ticks = 0;
        }
        self.touch.finish_tick();
        for friend in &mut self.friends {
            friend.input.finish_tick();
        }
    }

    pub(crate) fn sync_touch_bindings<'a>(
        &mut self,
        bindings: impl Iterator<Item = (Option<InputContext>, &'a [super::touch::TouchBinding])>,
    ) {
        self.touch.sync_bindings(self.context, bindings);
    }

    /// This screen is one to touch: show the controls on it, and say how to touch in every prompt
    /// until the player uses something else.
    pub(crate) fn show_touch(&mut self) {
        if !self.touch.visible {
            self.touch.visible = true;
            self.device = super::pad::Device::Touch;
        }
    }

    pub(crate) fn touch_down(&mut self, id: u64, pos: [f32; 2]) {
        self.physical = true;
        self.device = super::pad::Device::Touch;
        let accepts = self.accepts_play_presses();
        self.touch.down(id, pos, self.epoch, accepts);
    }

    pub(crate) fn touch_move(&mut self, id: u64, pos: [f32; 2]) {
        self.physical = true;
        let turned = self.touch.moved(id, pos);
        if let Some([delta_deg, down_deg]) = turned.filter(|_| !self.looks_held) {
            self.aims.turn(
                LookSource::Touch,
                [f64::from(delta_deg), -f64::from(down_deg)],
                self.context,
                &self.remap.borrow(),
            );
            self.heading += Angle::degrees(num_or_zero(delta_deg));
            if delta_deg.is_finite() {
                self.look_raw += f64::from(delta_deg);
            }
        }
        if let Some(times) = self.touch.pinched() {
            self.pinch_fingers(times);
        }
    }

    pub(crate) fn touch_up(&mut self, id: u64) {
        self.physical = true;
        self.touch.up(id);
    }

    pub(crate) fn touch_cancel(&mut self, id: u64) {
        self.touch.up(id);
    }

    pub(crate) fn needs_capture(&self, maps: impl Iterator<Item = CaptureBinding>) -> bool {
        !self.freed
            && maps.into_iter().any(|(context, wants)| {
                wants && context.is_none_or(|context| context == self.context)
            })
    }

    pub(crate) fn pointer(&mut self, position: [f32; 2], dx: f32) {
        self.position = position;
        self.movement([dx, 0.0]);
    }

    /// Turn the looks by the captured pointer's movement, right and down.
    pub(crate) fn movement(&mut self, [dx, dy]: [f32; 2]) {
        if self.captured && !self.looks_held {
            self.aims
                .turn_mouse([dx, dy], self.context, &self.remap.borrow());
            self.physical = true;
            self.heading += Angle::degrees(num_or_zero(dx * 0.15));
            if dx.is_finite() {
                self.look_raw += f64::from(dx * 0.15);
                if dx != 0.0 || (dy != 0.0 && self.aim_holds_mouse()) {
                    self.device = super::pad::Device::Keys;
                }
            }
        }
    }

    pub(crate) fn request(&self, wants_capture: bool) -> Option<PointerCapture> {
        match (self.captured, wants_capture) {
            (false, true) => Some(PointerCapture::Acquire),
            (true, false) => Some(PointerCapture::Release),
            _ => None,
        }
    }

    pub(crate) fn release_all(&mut self) {
        self.keys.fill(KeyState::default());
        self.pad_buttons.fill(KeyState::default());
        self.pad.reading.buttons = 0;
        self.touch.release_all();
        for friend in &mut self.friends {
            friend.input.release_all();
        }
    }

    pub(crate) fn captured(&mut self, captured: bool, wanted: bool) {
        self.let_go |= self.captured && !captured && wanted;
        self.captured = captured;
    }
}

pub(super) type CaptureBinding = (Option<InputContext>, bool);

/// Record a key or pad button going down or up. Returns whether it went down.
fn transition(entry: &mut KeyState, pressed: bool, epoch: u64, accepts_press: bool) -> bool {
    let down = pressed && !entry.held;
    if down {
        entry.latched = entry.epoch != epoch || !entry.latched;
        entry.epoch = epoch;
        entry.shared = accepts_press;
        entry.frames = entry.frames.saturating_add(1);
        entry.context_frames = entry.context_frames.saturating_add(1);
        if entry.shared {
            entry.shared_frames = entry.shared_frames.saturating_add(1);
            entry.ticks = entry.ticks.saturating_add(1);
        }
    } else if !pressed && entry.held {
        entry.released = true;
    }
    entry.held = pressed;
    down
}

/// Whether a heading's bindings read the mouse or touch look, and which pad stick axes they turn by.
fn look_sources(bindings: &[&str]) -> (bool, u8) {
    let mut mouse = false;
    let mut axes = 0_u8;
    for binding in bindings {
        if let Some(pad) = super::pad::Pad::parse(binding) {
            let axis = match pad.name() {
                "LEFT_STICK" => Some(0),
                "RIGHT_STICK" => Some(2),
                _ => pad.axis().filter(|axis| *axis < 4),
            };
            if let Some(axis) = axis {
                axes |= 1 << axis;
            }
        } else if matches!(
            super::pad::source_device(binding),
            Some(super::pad::Device::Keys | super::pad::Device::Touch)
        ) {
            mouse = true;
        }
    }
    (mouse, axes)
}

fn look_degrees(look: &super::pad::LookSetting, raw: f64) -> f64 {
    let (base, anchor) = look.base.unwrap_or((0.0, 0.0));
    let sign = if look.invert_x { -1.0 } else { 1.0 };
    base + (raw - anchor) * look.sensitivity * sign
}

use crate::input::device::{degrees_angle, num_or_zero};

pub use crate::input::device::{BoundField, DeviceInput, Field, Look, ScreenActions};
use crate::input::device::{DeviceSource, Reading};

// Only the screen knows the keys, pads, touch state and other hands.
struct Devices<'a> {
    screen: &'a ScreenInput,
    context: Option<InputContext>,
    at_tick: bool,
    local: bool,
}

impl<'a> Devices<'a> {
    fn new(screen: &'a ScreenInput, read: Reading) -> Self {
        Self {
            screen,
            context: read.context,
            at_tick: read.at_tick,
            local: read.local,
        }
    }

    fn active(&self) -> bool {
        self.screen.binding_epoch(self.context).is_some()
    }

    fn key(&self, name: &str) -> KeyState {
        let Some(key) = Key::named(name) else {
            return KeyState::default();
        };
        #[cfg(feature = "dev")]
        if self.local && self.active() {
            self.screen.reads.note_key(key);
        }
        self.everybody(|screen| screen.keys[key as usize])
    }

    /// Whatever a binding names that is up or down: a key, a pad's button or one on the screen.
    fn button(&self, binding: &str) -> KeyState {
        if let Some(label) = super::touch::parse_button_label(binding) {
            self.touch_button(label)
        } else if super::touch::is_touch_call(binding, "tap") {
            self.touch_tap()
        } else if let Some(pad) = super::pad::Pad::parse(binding) {
            self.pad_button(pad)
        } else {
            self.key(button_key(binding))
        }
    }

    fn pad_button(&self, pad: super::pad::Pad) -> KeyState {
        #[cfg(feature = "dev")]
        self.note_pad(pad);
        pad.button().map_or_else(KeyState::default, |button| {
            self.everybody(|screen| screen.pad_buttons[button])
        })
    }

    #[cfg(feature = "dev")]
    fn note_pad(&self, pad: super::pad::Pad) {
        if self.local && self.active() {
            self.screen.reads.note_pad(pad);
        }
    }

    /// Everybody whose devices this map hears: a menu in a picture that several people share hears
    /// them all, and an action of play only the person it is read for.
    fn heard(&self) -> impl Iterator<Item = &'a ScreenInput> {
        let friends = self.screen.friends.iter().filter(|_| self.local);
        std::iter::once(self.screen).chain(friends.map(|friend| &friend.input))
    }

    fn everybody(&self, read: impl Fn(&ScreenInput) -> KeyState) -> KeyState {
        self.heard()
            .map(|screen| self.button_state(screen, read(screen)))
            .reduce(KeyState::with)
            .unwrap_or_default()
    }

    fn button_state(&self, screen: &ScreenInput, mut state: KeyState) -> KeyState {
        if !self.active() {
            return KeyState::default();
        }
        state.frames = if !self.local {
            state.shared_frames
        } else if self.context.is_some() {
            state.context_frames
        } else {
            state.frames
        };
        if (self.context.is_some() && state.epoch != screen.epoch) || (!self.local && !state.shared)
        {
            state.held = false;
            state.released = false;
            state.latched = false;
        }
        state
    }

    fn held(&self, key: &str) -> i32 {
        i32::from(self.key(key).held)
    }

    fn axis(&self, negative: &str, positive: &str) -> Num {
        Num::from(self.held(positive) - self.held(negative))
    }

    fn touch_button_state(&self, state: super::touch::TouchButtonState) -> KeyState {
        if !self.active() {
            return KeyState::default();
        }
        let mut key = KeyState {
            held: state.held,
            epoch: state.epoch,
            shared: state.shared,
            frames: if !self.local {
                state.shared_frames
            } else if self.context.is_some() {
                state.context_frames
            } else {
                state.frames
            },
            context_frames: state.context_frames,
            shared_frames: state.shared_frames,
            ticks: state.ticks,
            released: state.released,
            latched: state.latched,
        };
        if (self.context.is_some() && key.epoch != self.screen.epoch)
            || (!self.local && !key.shared)
        {
            key.held = false;
            key.released = false;
            key.latched = false;
        }
        key
    }

    fn touch_button(&self, label: &str) -> KeyState {
        self.screen
            .touch
            .button(label)
            .map_or_else(KeyState::default, |state| self.touch_button_state(state))
    }

    fn touch_tap(&self) -> KeyState {
        self.touch_button_state(self.screen.touch.tap)
    }

    fn touch_stick(&self) -> crate::Vec2 {
        if !self.active() {
            return crate::Vec2::ZERO;
        }
        self.screen.touch.stick.map_or(crate::Vec2::ZERO, |stick| {
            crate::vec2(num_or_zero(stick.vector[0]), num_or_zero(stick.vector[1]))
        })
    }

    fn touch_drag_x(&self) -> Num {
        if !self.active() {
            return Num::ZERO;
        }
        num_or_zero(self.screen.touch.drag_x)
    }

    /// A pad control read as one axis: a stick's axis, a trigger's travel or the D-pad's direction.
    fn pad_axis(&self, pad: super::pad::Pad) -> Num {
        if !self.active() {
            return Num::ZERO;
        }
        #[cfg(feature = "dev")]
        self.note_pad(pad);
        let read = |screen: &ScreenInput| match pad.name() {
            "DPAD_X" => screen.pad.dpad()[0],
            "DPAD_Y" => screen.pad.dpad()[1],
            _ => pad.axis().map_or(0.0, |axis| screen.pad.axis(axis)),
        };
        num_or_zero(self.heard().map(read).sum())
    }

    /// A pad control read as a stick.
    fn pad_stick(&self, pad: super::pad::Pad) -> crate::Vec2 {
        if !self.active() {
            return crate::Vec2::ZERO;
        }
        #[cfg(feature = "dev")]
        self.note_pad(pad);
        let read = |screen: &ScreenInput| match pad.name() {
            "LEFT_STICK" => [screen.pad.axis(0), screen.pad.axis(1)],
            "RIGHT_STICK" => [screen.pad.axis(2), screen.pad.axis(3)],
            "DPAD" => screen.pad.dpad(),
            _ => [0.0; 2],
        };
        let [x, y] = self
            .heard()
            .map(read)
            .fold([0.0; 2], |sum, one| [sum[0] + one[0], sum[1] + one[1]]);
        crate::vec2(num_or_zero(x), num_or_zero(y))
    }

    /// Where the player has turned an aim to. It holds still while its context is not active.
    fn aim(&self, field: &Field<'_>) -> Option<Aim> {
        self.screen.aims.value(field.map, field.name)
    }

    fn heading(&self, field: &Field<'_>) -> Angle {
        let turned = self.screen.turned_headings.iter();
        let turned = turned.filter(|(map, name, _)| (*map, *name) == (field.map, field.name));
        let turned: f64 = turned.map(|(_, _, right)| right).sum();
        self.own_heading(field) + degrees_angle(turned)
    }

    fn own_heading(&self, field: &Field<'_>) -> Angle {
        let (mouse, axes) = look_sources(field.bindings);
        let remap = self.screen.remap.borrow();
        let look = field.key.and_then(|key| remap.look(key));
        match look {
            None if axes == 0 => {
                if mouse {
                    self.screen.heading
                } else {
                    Angle::ZERO
                }
            }
            None => degrees_angle(self.screen.raw_look(mouse, axes)),
            Some(look) => degrees_angle(look_degrees(look, self.screen.raw_look(mouse, axes))),
        }
    }
}

impl DeviceSource for ScreenInput {
    fn device(&self) -> super::pad::Device {
        self.device
    }
    fn sample_context(&self, required: Option<InputContext>) -> (InputContext, bool) {
        (self.context, self.binding_epoch(required).is_some())
    }
    fn bindings(
        &self,
        map: &'static str,
        fields: &'static [super::pad::FieldBinding],
        name: &'static str,
        bindings: &[&str],
        sample: &mut dyn FnMut(&Field<'_>),
    ) {
        let once = self.press_once && fields.iter().any(|field| field.holds && field.name == name);
        let remap = self.remap.borrow();
        if remap.is_plain() {
            drop(remap);
            sample(&Field {
                map,
                key: None,
                name,
                bindings,
                once,
            });
            return;
        }
        let key = super::pad::field_key(map, name);
        if let Some(sources) = remap.binding(&key) {
            let sources: Vec<String> = sources.to_vec();
            drop(remap);
            let sources: Vec<&str> = sources.iter().map(String::as_str).collect();
            sample(&Field {
                map,
                key: Some(&key),
                name,
                bindings: &sources,
                once,
            });
        } else {
            drop(remap);
            sample(&Field {
                map,
                key: Some(&key),
                name,
                bindings,
                once,
            });
        }
    }

    fn read_button(&self, read: Reading, field: &Field<'_>, target: &mut Button) {
        let input = Devices::new(self, read);
        let mut count = 0;
        let mut held = false;
        let mut released = false;
        for binding in field.bindings {
            let state = input.button(binding);
            let presses = if input.at_tick {
                state.ticks
            } else {
                state.frames
            };
            if field.once {
                // The press that lets it go is no press of the action.
                count += if state.latched { presses } else { 0 };
                held |= state.latched;
                released |= presses != 0 && !state.latched;
            } else {
                count += presses;
                held |= state.held;
                released |= state.released;
            }
        }
        target.held = held;
        target.pressed = count != 0;
        target.released = released && !held;
        let count = u8::try_from(count & 3).unwrap_or_default();
        target.presses = if input.at_tick {
            target.presses.wrapping_add(count) & 3
        } else {
            count
        };
    }
    fn read_pull(&self, read: Reading, field: &Field<'_>, target: &mut Pull) {
        let input = Devices::new(self, read);
        let mut value = Num::ZERO;
        for binding in field.bindings {
            let pad = super::pad::Pad::parse(binding);
            value = value.max(match pad {
                Some(pad) if pad.axis().is_some() => input.pad_axis(pad),
                _ if input.button(binding).held => Num::ONE,
                _ => Num::ZERO,
            });
        }
        *target = Pull::of(value);
    }
    fn read_axis(&self, read: Reading, field: &Field<'_>, target: &mut Axis) {
        let input = Devices::new(self, read);
        let mut value = Num::ZERO;
        for binding in field.bindings {
            if super::touch::is_touch_call(binding, "stick_x") {
                value += input.touch_stick().x;
                continue;
            }
            if super::touch::is_touch_call(binding, "drag_x") {
                value += input.touch_drag_x();
                continue;
            }
            if let Some(pad) = super::pad::Pad::parse(binding) {
                value += input.pad_axis(pad);
                continue;
            }
            let Some(pair) = axis_keys(binding) else {
                continue;
            };
            value += input.axis(pair[0], pair[1]);
        }
        *target = Axis::of(value);
    }
    fn read_stick(&self, read: Reading, field: &Field<'_>, target: &mut Stick) {
        let input = Devices::new(self, read);
        let mut value = crate::Vec2::ZERO;
        for binding in field.bindings {
            if super::touch::is_touch_call(binding, "stick") {
                value += input.touch_stick();
                continue;
            }
            if let Some(pad) = super::pad::Pad::parse(binding) {
                value += input.pad_stick(pad);
                continue;
            }
            let Some(axes) = stick_keys(binding) else {
                continue;
            };
            value += crate::vec2(input.axis(axes[0], axes[1]), input.axis(axes[2], axes[3]));
        }
        *target = Stick::toward(value);
    }
    fn read_aim(&self, read: Reading, field: &Field<'_>, target: &mut Aim) {
        let input = Devices::new(self, read);
        if let Some(aim) = input.aim(field) {
            *target = aim;
        }
    }
    fn read_zoom(&self, read: Reading, field: &Field<'_>, target: &mut crate::Zoom) {
        let input = Devices::new(self, read);
        if let Some(zoom) = input.screen.zooms.value(field.map, field.name) {
            *target = zoom;
        }
    }
    fn read_heading(&self, read: Reading, field: &Field<'_>, target: &mut Heading) {
        let input = Devices::new(self, read);
        *target = if input.active() {
            Heading::of(input.heading(field))
        } else {
            Heading::default()
        };
    }
}

#[cfg(feature = "dev")]
pub(super) type HandlerTrace = std::sync::Mutex<Vec<serde_json::Value>>;

/// The current screen's sampled shared or local action map.
///
/// ```
/// use thrum::{Button, LocalActions, MyInput};
/// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] pub close: Button }
/// fn closes(menu: MyInput<Menu>) -> bool { menu.close.pressed }
/// ```
pub struct MyInput<'a, A>(
    &'a A,
    super::pad::Device,
    #[cfg(feature = "dev")] Option<&'a HandlerTrace>,
);

impl<A> MyInput<'_, A> {
    /// The kind of device this player last used: keys, a pad or touch.
    ///
    /// ```
    /// use thrum::{Button, Device, LocalActions, MyInput};
    /// #[derive(LocalActions)] struct Menu { #[bind(Key::Escape)] close: Button }
    /// fn on_pad(menu: MyInput<Menu>) -> bool { menu.device() == Device::Pad }
    /// ```
    pub fn device(&self) -> super::pad::Device {
        self.1
    }
}

impl<A> Deref for MyInput<'_, A> {
    type Target = A;

    fn deref(&self) -> &A {
        #[cfg(feature = "dev")]
        if let Some(trace) = self.2 {
            trace
                .lock()
                .expect("frame trace")
                .push(serde_json::json!({"input_read":crate::names::type_name::<A>()}));
        }
        self.0
    }
}

impl<'a, A> MyInput<'a, A> {
    pub(super) fn from_sample(
        sample: &'a A,
        device: super::pad::Device,
        #[cfg(feature = "dev")] trace: Option<&'a HandlerTrace>,
    ) -> Self {
        Self(
            sample,
            device,
            #[cfg(feature = "dev")]
            trace,
        )
    }
}

/// Pointer state on the screen, in physical output pixels.
///
/// ```
/// fn visible(pointer: thrum::Pointer) -> bool { !pointer.captured() }
/// ```
#[derive(Clone, Copy)]
pub struct Pointer {
    position: [f32; 2],
    captured: bool,
}

impl Pointer {
    pub(super) fn from_input(input: &ScreenInput) -> Self {
        Self {
            position: input.position,
            captured: input.captured,
        }
    }

    /// The last pointer position in output pixels.
    ///
    /// ```
    /// fn at(pointer: thrum::Pointer) -> [f32; 2] { pointer.position() }
    /// ```
    pub fn position(self) -> [f32; 2] {
        self.position
    }

    /// Whether the platform has captured this pointer.
    ///
    /// ```
    /// fn captured(pointer: thrum::Pointer) -> bool { pointer.captured() }
    /// ```
    pub fn captured(self) -> bool {
        self.captured
    }
}

#[cfg(all(test, feature = "dev", not(target_arch = "wasm32")))]
mod camera_controls {
    use super::{ActionMap, DeviceInput, Key, ScreenActions, ScreenInput};
    use crate::{Aim, LocalActions, Zoom};

    #[derive(LocalActions)]
    struct View {
        #[bind(Mouse::wheel(), Touch::pinch(), Keys::UP_DOWN, Pad::RIGHT_STICK_Y)]
        #[zoom(0.5..=3.0)]
        zoom: Zoom,
        #[bind(Mouse::look(), Pad::RIGHT_STICK, Touch::look())]
        turn: Aim,
    }

    fn screen(remapped: bool) -> ScreenInput {
        let map = ActionMap::of::<View>();
        let mut screen = ScreenInput::default();
        screen.maps.push(map);
        screen.aims.watch(std::iter::once(map));
        screen.zooms.watch(std::iter::once(map));
        if remapped {
            let field = map
                .fields
                .iter()
                .find(|f| f.name == "zoom")
                .expect("View declares zoom");
            screen.remap.get_mut().bindings.push((
                map.key(field),
                vec![
                    "Keys::Left+Right".into(),
                    "Pad::DPAD_Y".into(),
                    "Mouse::wheel()".into(),
                    "Touch::pinch()".into(),
                ],
            ));
        }
        screen.captured(true, true);
        screen.key(Key::Up, true);
        screen.key(Key::Left, true);
        screen.pad.reading.axes[2] = 0.5;
        screen.pad.reading.axes[3] = -0.3;
        screen
    }

    fn turn(screen: &mut ScreenInput, i: usize) {
        let signed = if i % 14 < 6 { 1.0 } else { -1.0 };
        screen.movement([1.5, -2.25]);
        screen.turn_sticks(1.0 / 60.0);
        screen.wheel(signed * 12.0);
        screen.pinch(if i % 5 == 2 { 1.2 } else { 0.96 });
        screen.pinch_fingers(if i % 6 == 1 { 0.8 } else { 1.04 });
    }

    #[test]
    fn turning_zooming_and_checking_the_wheel_reuse_existing_bindings() {
        for remapped in [false, true] {
            let mut input = screen(remapped);
            turn(&mut input, 0);
            let ((), work) = thrum_test_support::allocations::count(|| {
                for i in 0..1024 {
                    turn(&mut input, i);
                    assert!(input.takes_wheel());
                    assert!(input.takes_pinch());
                }
            });
            assert_eq!(work.count, 0, "remapped {remapped} {work:?}");
        }
    }

    #[test]
    fn an_explicitly_empty_remap_stops_all_sources_until_reset() {
        let mut input = screen(true);
        input.remap.get_mut().bindings[0].1.clear();
        assert!(!input.takes_wheel());
        assert!(!input.takes_pinch());
        let zoom = |screen: &ScreenInput| {
            let mut value = View::default();
            value.sample(&DeviceInput::frame::<View>(screen));
            value.zoom.times()
        };
        let initial = zoom(&input);
        turn(&mut input, 1);
        assert_eq!(zoom(&input), initial);
        input.remap.get_mut().reset();
        assert!(input.takes_wheel());
        input.wheel(40.0);
        assert!(zoom(&input) > initial);
    }
}
