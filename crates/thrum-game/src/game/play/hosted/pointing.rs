//! The pointer can belong to a tool while it names a thing on the screen.
//! Route these events before the game or its interface sees them.
use super::input::DeviceEvent;
use crate::TestGame;
use thrum_app::PointerEvent;

/// Whether the person's pointer picks, and this event is its and not the game's.
pub(super) fn takes(game: &mut TestGame, event: &DeviceEvent) -> bool {
    let Some(link) = game.tools.link_mut() else {
        return false;
    };
    if link.pointing.on().is_none() {
        return false;
    }
    match event {
        DeviceEvent::Pointer(PointerEvent::Position(at)) => {
            link.pointing.moved(pixel(at.map(f64::from)));
        }
        DeviceEvent::Pointer(PointerEvent::Button(0, true)) => link.pointing.pressed(),
        DeviceEvent::Pointer(PointerEvent::Motion(_)) => {}
        // A button that was down when the pointing began is let go in the game.
        DeviceEvent::Pointer(PointerEvent::Button(_, down)) => return *down,
        DeviceEvent::Key(crate::Key::Escape, down) => {
            if *down {
                game.point(None);
            }
        }
        #[cfg(thrum_ui)]
        DeviceEvent::Interface(event) => return takes_interface(game, event),
        _ => return false,
    }
    true
}

#[cfg(thrum_ui)]
fn takes_interface(game: &mut TestGame, event: &thrum_ui::Event<thrum_app::KeyCode>) -> bool {
    use thrum_ui::{Contact, Event};
    let link = game.tools.link_mut().as_mut().expect("a tool is attached");
    match event {
        Event::Hover(at) | Event::Move(_, at) => link.pointing.moved(pixel(*at)),
        Event::Press {
            contact: Contact::Pointer(0) | Contact::Touch(_),
            position,
            ..
        } => {
            if let Some(at) = position {
                link.pointing.moved(pixel(*at));
            }
            link.pointing.pressed();
        }
        Event::Press {
            contact: Contact::Pointer(_),
            ..
        }
        | Event::Scroll(..) => {}
        Event::Press {
            contact: Contact::Key(thrum_app::KeyCode::Escape),
            ..
        } => game.point(None),
        _ => return false,
    }
    true
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "a pointer's place, held to the picture's first pixel"
)]
fn pixel(at: [f64; 2]) -> [u32; 2] {
    at.map(|axis| axis.max(0.0) as u32)
}
