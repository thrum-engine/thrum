//! Route device events to controls and the local input of one session.
//! The paint and accessibility paths receive the resulting screen state.
use super::{Display, UiKey, nodes::lift, typing};
use crate::game::screen::keys::mouse_key;
use crate::{
    TestGame,
    frame::{ViewerScreen, pad::PadIntent, ui::Edit},
};
use std::time::Duration;
use thrum_app::KeyCode;
use thrum_ui::{Contact, Direction, Event, Intent, Routed};

impl ViewerScreen {
    /// Each eye shares its primary player's text size and touch keyboard.
    pub(in crate::game) fn size_interface(&self, display: &mut Display) {
        let writing =
            self.input.device == crate::Device::Touch && self.interface.borrow().typing.is_some();
        display.enlarge(self.comfort().text_size.times(), writing);
    }
}

/// Give a button of the mouse to the action that waits for one, and not to what is under it. The
/// focus stays on the action meanwhile.
fn answer(event: &Event<UiKey>, screen: &mut ViewerScreen) -> bool {
    let pressed = match event {
        Event::Hover(_) => None,
        Event::Press {
            contact: Contact::Pointer(button),
            ..
        } => mouse_key(usize::from(*button)),
        _ => return false,
    };
    if !screen.interface.borrow().waits_for_mouse() {
        return false;
    }
    let Some(key) = pressed else {
        return true;
    };
    // The menu is all that hears it. So it is let go at once, and holds nothing in the play
    // that goes on.
    for down in [true, false] {
        screen.input.key(key, down);
    }
    true
}

impl Display {
    pub(in crate::game) fn hold_on(&mut self, now: Duration, game: &mut TestGame) {
        if let Some(repeat) = self.reaching.repeat(now) {
            self.deliver(repeat, None, now, game);
        }
    }

    #[cfg(feature = "dev")]
    fn note_route(&mut self, event: &Event<UiKey>, now: Duration, game: &TestGame) {
        use thrum_ui::Routing;
        let witness = self.router.disposition(event, now);
        let reason = match witness.routing {
            Routing::Activated => "activated",
            Routing::Cancelled => "cancelled",
            Routing::DisabledControl => "disabled_control",
            Routing::DisarmedScope => "disarmed_scope",
            Routing::ExclusiveScope => "exclusive_modal_scrim",
            Routing::SlidOffControl => "slid_off_control",
            Routing::SuspendedContact => "suspended_contact",
            Routing::PassedToGame => "passed_to_game",
            Routing::Handled => "handled",
            Routing::Ignored => "ignored",
        };
        let key = witness.node.and_then(|id| self.submitted_keys.get(&id));
        let interface = game.screens.active().primary().interface.borrow();
        let control = interface.controls().find(|c| Some(&c.id) == key);
        let modal = interface
            .submitted
            .iter()
            .find(|g| g.place.exclusive())
            .and_then(|g| {
                g.elements.iter().find_map(|e| match e {
                    super::Element::Text(title, ..) => Some(&title.text),
                    _ => None,
                })
            });
        let bounds = |b: thrum_ui::Box2| [b.origin[0], b.origin[1], b.size[0], b.size[1]];
        self.routes
            .as_mut()
            .expect("tracing")
            .push(serde_json::json!({
                "disposition":reason,"node":witness.node,"modal":modal,
                "control":control.map(|c|if c.detail.is_some(){"card"}else{"button"}),
                "label":control.map(|c|&c.label),"choice_key":control.and_then(super::choice_key),
                "drawn":witness.drawn.map(bounds),"hit":witness.hit.map(bounds)
            }));
    }

    pub(in crate::game) fn route(
        &mut self,
        event: Event<KeyCode>,
        now: Duration,
        game: &mut TestGame,
    ) {
        let Some(event) = typing::write(event, game) else {
            return;
        };
        let raw_key = match &event {
            Event::Press {
                contact: Contact::Key(code),
                ..
            } => crate::game::screen::keys::key(*code).map(|key| (key, true)),
            Event::Release(Contact::Key(code), _) | Event::Cancel(Contact::Key(code)) => {
                crate::game::screen::keys::key(*code).map(|key| (key, false))
            }
            _ => None,
        };
        // InputContext separates game actions from context-free local keys while a modal is open.
        let mut place = 0;
        if let Some((key, down)) = raw_key {
            let Some((whose, _)) = game.hand_key(key, down) else {
                return;
            };
            place = whose;
        }
        if game.session.record().recording.is_some()
            && let Some(raw) = crate::game::observation::ScreenEvent::from_interface(
                &event,
                crate::game::screen::keys::key,
            )
        {
            game.observe_input_at(place, || raw);
        }
        self.router.advance(now);
        let pointer_position = match &event {
            Event::Hover(position) | Event::Move(Contact::Pointer(_), position) => Some(*position),
            Event::Press {
                contact: Contact::Pointer(_),
                position,
                ..
            }
            | Event::Release(Contact::Pointer(_), position) => *position,
            _ => None,
        };
        self.deliver(lift(event), pointer_position, now, game);
    }

    /// Work the interface with a pad's menu control: a direction, activate or cancel.
    pub(in crate::game) fn route_pad(
        &mut self,
        intent: PadIntent,
        down: bool,
        now: Duration,
        game: &mut TestGame,
    ) {
        self.router.advance(now);
        self.reaching.hold_pad(intent, down, now);
        let contact = Contact::Key(UiKey::Pad(intent as u8));
        let event = if down {
            Event::Press {
                contact,
                position: None,
                intent: Some(match intent {
                    PadIntent::Up => Intent::Direction(Direction::Up),
                    PadIntent::Down => Intent::Direction(Direction::Down),
                    PadIntent::Left => Intent::Direction(Direction::Left),
                    PadIntent::Right => Intent::Direction(Direction::Right),
                    PadIntent::Activate => Intent::Activate,
                    PadIntent::Cancel => Intent::Cancel,
                }),
            }
        } else {
            Event::Release(contact, None)
        };
        self.deliver(event, None, now, game);
    }

    fn deliver(
        &mut self,
        event: Event<UiKey>,
        pointer_position: Option<[f64; 2]>,
        now: Duration,
        game: &mut TestGame,
    ) {
        if answer(&event, game.screens.active_mut().primary_mut()) {
            #[cfg(feature = "dev")]
            if let Some(routes) = &mut self.routes {
                routes.push(serde_json::json!({"disposition": "handled"}));
            }
            return;
        }
        #[cfg(feature = "dev")]
        if self.routes.is_some() {
            self.note_route(&event, now, game);
        }
        // A finger on a button is a finger in use, though the game never sees it.
        if let Event::Press {
            contact: Contact::Touch(_),
            ..
        } = &event
        {
            game.screens.active_mut().primary_mut().input.device = crate::Device::Touch;
        }
        let Some(event) = self.gestures().reach(
            event,
            now,
            game.screens.active_mut().primary_mut().interface.get_mut(),
        ) else {
            return;
        };
        let down = match &event {
            Event::Press {
                intent: Some(Intent::Direction(way @ (Direction::Up | Direction::Down))),
                ..
            } => Some(*way == Direction::Down),
            _ => None,
        };
        let by_key = match &event {
            Event::Press {
                contact: Contact::Key(_),
                ..
            }
            | Event::Repeat(_) => Some(self.router.focus()),
            _ => None,
        };
        let released = match &event {
            Event::Release(Contact::Pointer(_) | Contact::Touch(_), at) => *at,
            _ => None,
        };
        let routed = self.router.route(event, now);
        if let Some(before) = by_key {
            if self.router.focus() == before {
                if let Some(down) = down {
                    self.gestures().read_on(down);
                }
            } else {
                self.reaching.follow = true;
            }
        }
        match routed {
            Some(Routed::Activated(node)) => {
                self.activation = Some(node);
                if let Some(&key) = self.submitted_keys.get(&node) {
                    let edit = released.map_or(Edit::Press, |at| self.placed.pressed_part(key, at));
                    let interface = game.screens.active_mut().primary_mut().interface.get_mut();
                    if released.is_some() && interface.is_field(key) {
                        interface.edits.push((key, Edit::Take));
                    } else if edit == Edit::Press {
                        interface.activation = Some(key);
                    } else {
                        interface.edits.push((key, edit));
                    }
                }
            }
            Some(Routed::Cancelled(_)) => {
                game.screens
                    .active_mut()
                    .primary_mut()
                    .interface
                    .get_mut()
                    .close_letters();
            }
            Some(Routed::Interrupted | Routed::Game(Event::Interrupted)) => {
                game.screens.active_mut().primary_mut().input.release_all();
            }
            Some(Routed::Game(event)) => {
                if let Some(position) = pointer_position {
                    #[expect(
                        clippy::cast_possible_truncation,
                        reason = "window pixels fit the SDK's f32 pointer precision"
                    )]
                    let point = position.map(|v| v as f32);
                    game.screens
                        .active_mut()
                        .primary_mut()
                        .input
                        .pointer(point, 0.0);
                }
                forward_pointer(&event, f64::from(self.scale), game);
            }
            _ => {}
        }
        if self.open && self.focus != self.focused() {
            self.focus = self.focused();
            game.screens
                .active_mut()
                .primary_mut()
                .interface
                .get_mut()
                .focus = self.focus;
        }
    }
}

/// The wheel or a pinch over a game that draws no interface.
pub(in crate::game) fn forward_wheel(event: &Event<KeyCode>, game: &mut TestGame) {
    match *event {
        Event::Scroll(at, by) => {
            game.observe_input(|| crate::game::observation::ScreenEvent::Scroll(at, by));
            game.screens.active_mut().primary_mut().input.wheel(by[1]);
        }
        Event::Pinch(at, times) => {
            game.observe_input(|| crate::game::observation::ScreenEvent::Pinch(at, times));
            game.screens.active_mut().primary_mut().input.pinch(times);
        }
        _ => {}
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "interface touch coordinates fit f32"
)]
fn forward_pointer(event: &Event<UiKey>, density: f64, game: &mut TestGame) {
    // Touch controls work in points of the display, where a thumb has one size.
    let point = |at: &[f64; 2]| at.map(|pixels| (pixels / density) as f32);
    match event {
        Event::Press {
            contact: Contact::Pointer(button),
            ..
        }
        | Event::Release(Contact::Pointer(button), _)
        | Event::Cancel(Contact::Pointer(button)) => {
            if let Some(key) = mouse_key(usize::from(*button)) {
                game.screens
                    .active_mut()
                    .primary_mut()
                    .input
                    .key(key, matches!(event, Event::Press { .. }));
            }
        }
        Event::Press {
            contact: Contact::Touch(id),
            position: Some(pos),
            ..
        } => {
            game.sync_touch_bindings();
            game.screens
                .active_mut()
                .primary_mut()
                .input
                .touch_down(*id, point(pos));
        }
        Event::Move(Contact::Touch(id), pos) => {
            game.screens
                .active_mut()
                .primary_mut()
                .input
                .touch_move(*id, point(pos));
        }
        Event::Release(Contact::Touch(id), _) => {
            game.screens.active_mut().primary_mut().input.touch_up(*id);
        }
        Event::Cancel(Contact::Touch(id)) => {
            game.screens
                .active_mut()
                .primary_mut()
                .input
                .touch_cancel(*id);
        }
        // What scrolls on the screen has had its part of it.
        Event::Scroll(_, by) => game.screens.active_mut().primary_mut().input.wheel(by[1]),
        Event::Pinch(_, times) => game.screens.active_mut().primary_mut().input.pinch(*times),
        _ => {}
    }
}
