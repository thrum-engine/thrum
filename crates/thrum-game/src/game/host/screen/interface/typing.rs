//! Writing and accessibility commands enter through the same screen input
//! path as keys. Reading a submitted layout never accepts one of them.
use crate::{
    TestGame,
    frame::ui::{END, START},
    game::observation::ScreenEvent as Raw,
};
use thrum_app::KeyCode;
use thrum_ui::{Ask, Contact, Event, TextSource};

/// Take what is for the field the player writes in, and what a reader asks. What is left goes on
/// to the rest of the interface and to play.
pub(super) fn write(event: Event<KeyCode>, game: &mut TestGame) -> Option<Event<KeyCode>> {
    if let Event::Press {
        contact: Contact::Key(code),
        ..
    }
    | Event::Repeat(Contact::Key(code)) = &event
        && for_the_line(*code, game)
    {
        return None;
    }
    match event {
        Event::Ask(ask) => asked(ask, game),
        Event::Text(text, TextSource::Typed | TextSource::Paste) => {
            typed(&text, game);
        }
        Event::Press {
            contact: Contact::Key(code),
            ..
        } => {
            let key = crate::game::screen::keys::key(code);
            if !game
                .screens
                .active_mut()
                .primary_mut()
                .interface
                .get_mut()
                .writes_with(key)
            {
                return Some(event);
            }
            if let Some(key) = key {
                game.observe_input(|| Raw::Key(format!("{key:?}"), true));
            }
        }
        Event::Repeat(Contact::Key(code)) => {
            let key = crate::game::screen::keys::key(code);
            if !game
                .screens
                .active_mut()
                .primary_mut()
                .interface
                .get_mut()
                .writes_with(key)
            {
                return Some(event);
            }
        }
        event => return Some(event),
    }
    None
}

/// Take a key that is only for writing, and is none of a game's own. False if nobody writes.
fn for_the_line(code: KeyCode, game: &mut TestGame) -> bool {
    match code {
        KeyCode::Home => typed(START.encode_utf8(&mut [0; 4]), game),
        KeyCode::End => typed(END.encode_utf8(&mut [0; 4]), game),
        KeyCode::Escape
            if game
                .screens
                .active_mut()
                .primary_mut()
                .interface
                .get_mut()
                .close_letters()
                .is_some() =>
        {
            game.observe_input(|| Raw::Key(format!("{:?}", crate::Key::Escape), true));
            true
        }
        _ => false,
    }
}

/// Letters for the field the player writes in. Nobody else has them. False if there is no field.
pub(super) fn typed(text: &str, game: &mut TestGame) -> bool {
    let taken = game
        .screens
        .active_mut()
        .primary_mut()
        .interface
        .get_mut()
        .typed(text);
    if taken {
        // A phone's keyboard is still the finger's.
        if game.screens.active().primary().input.device == crate::Device::Pad {
            game.screens.active_mut().primary_mut().input.device = crate::Device::Keys;
        }
        game.observe_input(|| Raw::Typed(text.to_owned()));
    }
    taken
}

/// Take what a reader or the system's keyboard asks.
fn asked(ask: Ask, game: &mut TestGame) {
    let (Ask::Press(id) | Ask::Focus(id) | Ask::Step(id, _) | Ask::Write(id, ..) | Ask::Enter(id)) =
        ask;
    let label = {
        let interface = game.screens.active().primary().interface.borrow();
        let mut controls = interface.controls();
        let Some(control) = controls.find(|control| control.id == id && control.enabled) else {
            return;
        };
        control.label.clone()
    };
    let raw = match &ask {
        Ask::Press(_) => Some(Raw::ClickLabel(label)),
        Ask::Enter(_) => Some(Raw::Key("Enter".to_owned(), true)),
        Ask::Write(_, text, _) => Some(Raw::SetValue(label, text.clone())),
        Ask::Focus(_) | Ask::Step(..) => None,
    };
    if let Some(raw) = raw {
        game.observe_input(|| raw);
    }
    game.screens
        .active_mut()
        .primary_mut()
        .interface
        .get_mut()
        .asked(ask);
}
