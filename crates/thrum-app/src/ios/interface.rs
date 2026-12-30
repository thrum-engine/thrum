//! UIKit output geometry and first-chance input routing.

use std::ffi::c_void;

use thrum_ui::{Ask, Contact, Event, Routed, TextSource};
use winit::{
    event::{ElementState, KeyEvent},
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use super::game::MobileGame;
use crate::ios_gesture::{Gesture, Phase};
use crate::{
    KeyCode, OutputMetrics,
    reader::{Reader, letters},
};

/// What the system hears of the screen, and what of its own keyboard is up.
#[derive(Default)]
pub(super) struct Voice {
    reader: Option<Reader>,
    /// The field that the system's keyboard writes in.
    writing: Option<u64>,
}

#[expect(
    unsafe_code,
    reason = "read the borrowed UIKit view synchronously on its main thread"
)]
pub(super) fn output(window: &Window, extent: [u32; 2]) -> Option<OutputMetrics> {
    unsafe extern "C" {
        fn thrum_ios_safe_area(view: *mut c_void, insets: *mut f64);
    }
    let RawWindowHandle::UiKit(handle) = window.window_handle().ok()?.as_raw() else {
        return None;
    };
    let mut insets = [0.0; 4];
    // SAFETY: The shell owns this live window and the output buffer outlives the call.
    unsafe { thrum_ios_safe_area(handle.ui_view.as_ptr(), insets.as_mut_ptr()) };
    Some(OutputMetrics {
        extent,
        density: window.scale_factor(),
        insets,
    })
}

impl Voice {
    /// Let the system's reader find the game in this window, which is not shown yet.
    #[expect(unsafe_code, reason = "the reader asks the window's own view")]
    pub(super) fn listen(&mut self, window: &Window, title: &str) {
        let previous = std::mem::take(self);
        let handle = window.window_handle().map(|handle| handle.as_raw());
        if let Ok(RawWindowHandle::UiKit(handle)) = handle {
            // SAFETY: The view is the new window's, which the reader keeps.
            let mut reader = unsafe { Reader::new(handle.ui_view.as_ptr(), title) };
            if let Some(old) = previous.reader {
                reader.carry_from(&old);
                if previous.writing.is_some() {
                    window.set_ime_allowed(true);
                }
                self.writing = previous.writing;
            }
            self.reader = Some(reader);
        }
    }

    /// Letters from the system's keyboard, whose return key is a field's end.
    pub(super) fn keyboard(&self, event: &KeyEvent) -> Option<Event<KeyCode>> {
        if event.state != ElementState::Pressed {
            return None;
        }
        if event
            .text
            .as_deref()
            .is_some_and(|text| text == "\n" || text == "\r")
            && let Some(id) = self.writing
        {
            return Some(Event::Ask(Ask::Enter(id)));
        }
        letters(event).map(|text| Event::Text(text, TextSource::Typed))
    }

    /// Tell the system's reader what the screen says now, bring its keyboard up for a field and take
    /// it away after, and take what the reader asks.
    pub(super) fn speak<G: MobileGame>(
        &mut self,
        input: &mut G::Input,
        window: &Window,
    ) -> Vec<Ask> {
        if let Some(listens) = self.reader.as_ref().and_then(Reader::listens) {
            G::reader_listens(input, listens);
        }
        if let Some(spoken) = G::spoken(input) {
            let writing = spoken.writing.map(|(id, _)| id);
            if writing.is_some() != self.writing.is_some() {
                window.set_ime_allowed(writing.is_some());
            }
            self.writing = writing;
            if let Some(reader) = &mut self.reader {
                reader.hear(&spoken, [1.0; 2]);
            }
        }
        self.reader.as_ref().map_or_default(Reader::asks)
    }
}

pub(super) fn touch(id: u64, phase: Phase, location: [f64; 2]) -> Event<KeyCode> {
    let contact = Contact::Touch(id);
    match phase {
        Phase::Started => Event::Press {
            contact,
            position: Some(location),
            intent: None,
        },
        Phase::Moved => Event::Move(contact, location),
        Phase::Ended => Event::Release(contact, Some(location)),
        Phase::Cancelled => Event::Cancel(contact),
    }
}

/// Take the last change sent by the routed contacts, preserving the order of the gesture.
pub(super) fn axes(
    gesture: &mut Gesture,
    events: impl Iterator<Item = Routed<KeyCode>>,
    ui_scale: f64,
    density: f64,
) -> Option<[f32; 3]> {
    let physical = |point: [f64; 2]| point.map(|axis| axis * ui_scale);
    let mut axes = None;
    for routed in events {
        let next = match routed {
            Routed::Game(Event::Press {
                contact: Contact::Touch(id),
                position: Some(point),
                ..
            }) => gesture.touch(id, Phase::Started, physical(point), density),
            Routed::Game(Event::Move(Contact::Touch(id), point)) => {
                gesture.touch(id, Phase::Moved, physical(point), density)
            }
            Routed::Game(Event::Release(Contact::Touch(id), Some(point))) => {
                gesture.touch(id, Phase::Ended, physical(point), density)
            }
            Routed::Game(Event::Cancel(Contact::Touch(id))) => {
                gesture.touch(id, Phase::Cancelled, [0.0; 2], density)
            }
            Routed::Interrupted => gesture.interrupt(),
            Routed::Resumed(held) => {
                let touches =
                    held.into_iter()
                        .filter_map(|held| match (held.contact, held.position) {
                            (Contact::Touch(id), Some(point)) => Some((id, physical(point))),
                            _ => None,
                        });
                gesture.resume(touches, density)
            }
            _ => None,
        };
        axes = next.or(axes);
    }
    axes
}
