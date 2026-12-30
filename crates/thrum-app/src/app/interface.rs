use std::collections::BTreeSet;

use objc2_app_kit::{NSPasteboard, NSPasteboardAccessBehavior, NSPasteboardTypeString};
use objc2_foundation::NSString;
use thrum_ui::{Contact, Event, TextSource};
use winit::{
    event::{ElementState, KeyEvent, MouseButton, MouseScrollDelta, Touch, TouchPhase},
    keyboard::ModifiersState,
    raw_window_handle::{HasWindowHandle, RawWindowHandle},
    window::Window,
};

use crate::{ClipboardAccess, Game, KeyCode, reader::Reader};

#[derive(Default)]
pub(super) struct WindowInput {
    pub(super) modifiers: ModifiersState,
    cursor: Option<[f64; 2]>,
    buttons: BTreeSet<u16>,
    paste_held: bool,
    /// Whether the system's input methods write in a field now.
    writing: bool,
    /// The system's reader, for a player who does not see the screen.
    reader: Option<Reader>,
}

impl WindowInput {
    /// Let go of everything that is held.
    pub(super) fn release(&mut self) {
        *self = Self {
            writing: self.writing,
            reader: self.reader.take(),
            ..Self::default()
        };
    }

    /// Let the system's reader find the game in this window, which is not shown yet.
    #[expect(unsafe_code, reason = "the reader asks the window's own view")]
    pub(super) fn listen(&mut self, window: &Window, title: &str) {
        let handle = window.window_handle().map(|handle| handle.as_raw());
        if let Ok(RawWindowHandle::AppKit(handle)) = handle {
            // SAFETY: The view is the open window's, which the reader keeps.
            self.reader = Some(unsafe { Reader::new(handle.ns_view.as_ptr(), title) });
        }
    }

    /// Letters go to the field that a player writes in, ahead of the keys they are on. The game
    /// drops them where there is none.
    pub(super) fn text(&self, event: &KeyEvent) -> Option<Event<KeyCode>> {
        let held = self.modifiers;
        if event.state != ElementState::Pressed || held.super_key() || held.control_key() {
            return None;
        }
        crate::reader::letters(event).map(|text| Event::Text(text, TextSource::Typed))
    }

    /// Tell the system's reader and its input methods what the screen says now, and take what the
    /// reader asks.
    pub(super) fn speak(
        &mut self,
        game: &mut impl Game,
        window: &Window,
        shown: Option<[u32; 2]>,
    ) -> Vec<thrum_ui::Ask> {
        if let Some(listens) = self.reader.as_ref().and_then(Reader::listens) {
            game.reader_listens(listens);
        }
        if let Some(spoken) = game.spoken() {
            let bounds = window.inner_size();
            let [wide, high] = shown.unwrap_or([bounds.width, bounds.height]);
            let scale = [
                f64::from(bounds.width) / f64::from(wide.max(1)),
                f64::from(bounds.height) / f64::from(high.max(1)),
            ];
            let writing = spoken.writing.is_some();
            if std::mem::replace(&mut self.writing, writing) != writing {
                window.set_ime_allowed(writing);
            }
            if let Some(field) = spoken.writing.and_then(|(id, _)| spoken.part(id)) {
                let [x, y, wide, high] = field.bounds;
                window.set_ime_cursor_area(
                    winit::dpi::PhysicalPosition::new(x * scale[0], y * scale[1]),
                    winit::dpi::PhysicalSize::new(wide * scale[0], high * scale[1]),
                );
            }
            if let Some(reader) = &mut self.reader {
                reader.hear(&spoken, scale);
            }
        }
        self.reader.as_ref().map_or_default(Reader::asks)
    }

    /// The window took the keyboard or gave it up, which a reader follows.
    pub(super) fn focus(&mut self, focused: bool) {
        if let Some(reader) = &mut self.reader {
            reader.focused(focused);
        }
    }

    pub(super) fn key(
        &mut self,
        game: &mut impl Game,
        code: KeyCode,
        state: ElementState,
        repeat: bool,
        unattended: bool,
    ) -> Option<Event<KeyCode>> {
        let pressed = state == ElementState::Pressed;
        if code == KeyCode::KeyV {
            if !pressed && std::mem::take(&mut self.paste_held) {
                return None;
            }
            if pressed && self.paste_held {
                return None;
            }
            if pressed && !repeat && self.modifiers.super_key() {
                self.paste_held = true;
                let text = paste(unattended);
                game.clipboard_result(ClipboardAccess::Read, text.is_some());
                return text.map(|text| Event::Text(text, TextSource::Paste));
            }
        }
        Some(crate::interface_key(
            code,
            pressed,
            repeat,
            self.modifiers.shift_key(),
        ))
    }

    pub(super) fn pointer<'a>(
        &'a mut self,
        window: Option<&'a Window>,
        presented: Option<crate::DisplayRecord>,
    ) -> Pointer<'a> {
        Pointer {
            input: self,
            window,
            presented,
        }
    }

    pub(super) fn dragging(&self) -> bool {
        !self.buttons.is_empty()
    }

    pub(super) fn leave(&mut self) {
        self.cursor = None;
    }
}

pub(super) fn flush_clipboard_copy(game: &mut impl Game) {
    if let Some(text) = game.take_clipboard_copy() {
        game.clipboard_result(ClipboardAccess::Write, copy(&text));
    }
}

/// Backing coordinates use the last presented picture, even while the window resizes.
pub(super) struct Pointer<'a> {
    input: &'a mut WindowInput,
    window: Option<&'a Window>,
    presented: Option<crate::DisplayRecord>,
}

impl Pointer<'_> {
    fn picture_point(&self, point: [f64; 2]) -> [f64; 2] {
        let (Some(window), Some(presented)) = (self.window, self.presented) else {
            return point;
        };
        let bounds = window.inner_size();
        map_picture_point(
            point,
            [bounds.width, bounds.height],
            presented.output.output_extent,
        )
    }

    pub(super) fn cursor(
        &mut self,
        point: [f64; 2],
    ) -> impl Iterator<Item = Event<KeyCode>> + use<> {
        self.input.cursor = Some(point);
        let point = self.picture_point(point);
        let buttons = self.input.buttons.clone();
        let hover = buttons.is_empty().then_some(Event::Hover(point));
        hover.into_iter().chain(
            buttons
                .into_iter()
                .map(move |button| Event::Move(Contact::Pointer(button), point)),
        )
    }

    pub(super) fn mouse(&mut self, button: MouseButton, state: ElementState) -> Event<KeyCode> {
        let button = match button {
            MouseButton::Left => 0,
            MouseButton::Right => 1,
            MouseButton::Middle => 2,
            MouseButton::Back => 3,
            MouseButton::Forward => 4,
            MouseButton::Other(number) => number.saturating_add(5),
        };
        let contact = Contact::Pointer(button);
        let position = self.input.cursor.map(|point| self.picture_point(point));
        if state == ElementState::Pressed {
            self.input.buttons.insert(button);
            Event::Press {
                contact,
                position,
                intent: None,
            }
        } else {
            self.input.buttons.remove(&button);
            Event::Release(contact, position)
        }
    }

    /// Where the pointer is on the picture. A game without an interface is not told where, and nothing is there.
    fn position(&self) -> [f64; 2] {
        self.input
            .cursor
            .map_or([-1e6; 2], |cursor| self.picture_point(cursor))
    }

    /// A wheel or two fingers on a trackpad moved what is under the pointer.
    pub(super) fn wheel(&self, delta: MouseScrollDelta) -> Event<KeyCode> {
        /// How far one notch of a wheel goes, in points.
        const NOTCH: f64 = 40.0;
        let by = match delta {
            MouseScrollDelta::LineDelta(x, y) => [x, y].map(|lines| whole(lines) * NOTCH),
            MouseScrollDelta::PixelDelta(pixels) => {
                let density = self.window.map_or(1.0, Window::scale_factor);
                [pixels.x, pixels.y].map(|side| side / density)
            }
        };
        Event::Scroll(self.position(), by)
    }

    /// Two fingers moved apart on a trackpad, by so large a part of what is under the pointer.
    pub(super) fn pinch(&self, larger: f64) -> Event<KeyCode> {
        Event::Pinch(self.position(), 1.0 + larger)
    }

    pub(super) fn touch(&self, touch: Touch) -> Event<KeyCode> {
        let contact = Contact::Touch(touch.id);
        let point = self.picture_point([touch.location.x, touch.location.y]);
        match touch.phase {
            TouchPhase::Started => Event::Press {
                contact,
                position: Some(point),
                intent: None,
            },
            TouchPhase::Moved => Event::Move(contact, point),
            TouchPhase::Ended => Event::Release(contact, Some(point)),
            TouchPhase::Cancelled => Event::Cancel(contact),
        }
    }
}

// Both the pointer and the live bounds are in backing pixels. The layer
// fills those bounds with the last submitted picture during a resize.
fn map_picture_point(point: [f64; 2], bounds: [u32; 2], picture: [u32; 2]) -> [f64; 2] {
    if bounds == picture {
        return point;
    }
    [
        point[0] / f64::from(bounds[0].max(1)) * f64::from(picture[0]),
        point[1] / f64::from(bounds[1].max(1)) * f64::from(picture[1]),
    ]
}

#[expect(
    unsafe_code,
    reason = "AppKit's exported NSString constant has static lifetime"
)]
fn paste(unattended: bool) -> Option<String> {
    let board = NSPasteboard::generalPasteboard();
    if unattended && board.accessBehavior() != NSPasteboardAccessBehavior::AlwaysAllow {
        return None;
    }
    // SAFETY: the AppKit framework owns this immutable type constant.
    board
        .stringForType(unsafe { NSPasteboardTypeString })
        .map(|text| text.to_string())
}

#[expect(
    unsafe_code,
    reason = "AppKit's exported NSString constant has static lifetime"
)]
fn copy(text: &str) -> bool {
    let board = NSPasteboard::generalPasteboard();
    board.clearContents();
    // SAFETY: the AppKit framework owns this immutable type constant.
    board.setString_forType(&NSString::from_str(text), unsafe { NSPasteboardTypeString })
}

/// The lines a wheel went, with any part of one as a whole. A Mac makes a notch that is turned slowly a
/// tenth of a line, and it is a notch all the same.
fn whole(lines: f32) -> f64 {
    f64::from(lines.abs().ceil().copysign(lines))
}

#[cfg(test)]
mod tests {
    use super::{map_picture_point, whole};

    #[test]
    fn a_notch_turned_slowly_is_a_whole_one() {
        let said = [0.1, -0.1, 1.0, -1.0, 2.3, 0.0];
        assert_eq!(said.map(whole), [1.0, -1.0, 1.0, -1.0, 3.0, 0.0]);
    }

    #[test]
    fn picture_point_uses_the_picture_still_on_screen_in_both_directions() {
        let window = [1920, 1080];
        let fullscreen = [3456, 2168];
        let scaled = [2938, 1843];
        assert_eq!(
            map_picture_point([1728.0, 1084.0], fullscreen, window),
            [960.0, 540.0]
        );
        assert_eq!(
            map_picture_point([960.0, 540.0], window, scaled),
            [1469.0, 921.5]
        );
        assert_eq!(
            map_picture_point([96.5, 54.5], window, window),
            [96.5, 54.5]
        );
    }

    #[test]
    fn every_held_button_moves_in_order_until_release_or_interruption() {
        use super::WindowInput;
        use thrum_ui::{Contact, Event};
        use winit::event::{ElementState, MouseButton};

        let mut input = WindowInput::default();
        let point = [11.5, 26.0];
        let mut pointer = input.pointer(None, None);
        assert_eq!(pointer.cursor(point).next(), Some(Event::Hover(point)));
        pointer.mouse(MouseButton::Right, ElementState::Pressed);
        pointer.mouse(MouseButton::Left, ElementState::Pressed);
        assert_eq!(
            pointer.cursor(point).collect::<Vec<_>>(),
            [
                Event::Move(Contact::Pointer(0), point),
                Event::Move(Contact::Pointer(1), point)
            ]
        );
        assert_eq!(
            pointer.mouse(MouseButton::Left, ElementState::Released),
            Event::Release(Contact::Pointer(0), Some(point))
        );
        assert_eq!(
            pointer.cursor(point).collect::<Vec<_>>(),
            [Event::Move(Contact::Pointer(1), point)]
        );
        input.release();
        assert_eq!(
            input.pointer(None, None).cursor(point).next(),
            Some(Event::Hover(point))
        );
    }
}
