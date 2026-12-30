//! Stable identities for layout, input, and reports of the same interface.

use crate::frame::ui::Place;
use std::collections::HashMap;
use thrum_app::KeyCode;
use thrum_ui::{Contact, Event, NodeId};

/// The interface's key type: the window's keys and the pad's menu controls, each bound to an intent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(super) enum UiKey {
    Key(KeyCode),
    Pad(u8),
}

fn lift_contact(contact: Contact<KeyCode>) -> Contact<UiKey> {
    match contact {
        Contact::Key(code) => Contact::Key(UiKey::Key(code)),
        Contact::Pointer(button) => Contact::Pointer(button),
        Contact::Touch(id) => Contact::Touch(id),
    }
}

pub(super) fn lift(event: Event<KeyCode>) -> Event<UiKey> {
    match event {
        Event::Press {
            contact,
            position,
            intent,
        } => Event::Press {
            contact: lift_contact(contact),
            position,
            intent,
        },
        Event::Repeat(contact) => Event::Repeat(lift_contact(contact)),
        Event::Move(contact, at) => Event::Move(lift_contact(contact), at),
        Event::Hover(at) => Event::Hover(at),
        Event::Scroll(at, by) => Event::Scroll(at, by),
        Event::Pinch(at, times) => Event::Pinch(at, times),
        Event::Release(contact, at) => Event::Release(lift_contact(contact), at),
        Event::Cancel(contact) => Event::Cancel(lift_contact(contact)),
        Event::Interrupted => Event::Interrupted,
        Event::Text(text, source) => Event::Text(text, source),
        Event::Ask(ask) => Event::Ask(ask),
    }
}

pub(super) const MODAL: NodeId = 1;
/// The side of the square a finger is given on a smaller control, in points of the display.
pub(super) const FINGER: f64 = 44.0;
/// Rows one interface may draw: a full screen of text is about two thousand letters, and as many
/// shadows where it stands on the scene. Two hundred names over heads are some five thousand more.
pub(super) const ROWS: u32 = 16384;

/// What a part of the interface is, the same from one picture to the next.
#[derive(Clone, Copy, Debug, Hash, Eq, PartialEq)]
pub(super) enum Identity {
    /// A part of an element: its text, a bar's track and fill, a prompt's caps and caption.
    Element(usize, usize, usize),
    /// The panel behind a run of one group's elements.
    Panel(usize, usize),
    /// A part of a control. Part 0 is what is pressed.
    Control(u64, u8),
    TouchStick(u8),
    TouchButton(usize, u8),
    /// A part of the thumb beside a column that scrolls.
    Thumb(Place, u8),
    Scrim,
}

pub(super) fn node(identities: &mut HashMap<Identity, NodeId>, identity: Identity) -> NodeId {
    let next = 4 + u32::try_from(identities.len()).expect("interface node count fits u32");
    *identities.entry(identity).or_insert(next)
}
