//! One ordered stream from the shell to its frame owner. A frame claims one
//! batch at a time. Calls made while it handles that batch can queue the next.

use crate::Key;
use std::sync::{Arc, Mutex};
use thrum_app::PointerEvent;

/// A shell's gamepad route: what every pad says each frame, and the sink for rumble.
pub(in crate::game::play) trait PadRoute: Send {
    /// Every pad that is plugged in, as it reads now.
    fn read(&mut self) -> Vec<(crate::PadId, crate::input::pad::PadReading)>;
    /// Play a rumble pulse the game asked for on one pad.
    fn rumble(&mut self, pad: crate::PadId, pulse: crate::frame::RumblePulse);
}

pub(in crate::game::play) enum DeviceEvent {
    Key(Key, bool),
    Pointer(PointerEvent),
    #[cfg(thrum_ui)]
    Interface(thrum_ui::Event<thrum_app::KeyCode>),
    FocusLost,
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    Window(thrum_app::WindowState),
    #[cfg(any(target_os = "macos", target_arch = "wasm32"))]
    Rewind(usize),
    #[cfg(all(feature = "dev", target_os = "macos"))]
    OpenTools,
    #[cfg(feature = "dev")]
    KeepMoment,
}

/// Clones send to one host. No caller gains a lock or the pending vector.
#[derive(Clone, Default)]
pub(in crate::game::play) struct SharedInput(Arc<Mutex<Vec<DeviceEvent>>>);

impl SharedInput {
    pub(in crate::game::play) fn push(&self, event: DeviceEvent) {
        self.0.lock().expect("platform input").push(event);
    }

    /// Keep a key transition or a witness sequence together.
    #[cfg(target_os = "macos")]
    pub(in crate::game::play) fn extend<const N: usize>(&self, events: [DeviceEvent; N]) {
        self.0.lock().expect("platform input").extend(events);
    }

    pub(super) fn inbox(&self) -> Inbox {
        Inbox {
            pending: self.clone(),
            batch: Vec::new(),
        }
    }
}

/// A running frame's reusable event storage. A failed callback drops the
/// remaining events of that frame while later arrivals stay pending.
pub(super) struct Inbox {
    pending: SharedInput,
    batch: Vec<DeviceEvent>,
}

impl Inbox {
    #[cfg(any(target_os = "macos", target_os = "ios"))]
    pub(super) fn pending(&self) -> &SharedInput {
        &self.pending
    }

    pub(super) fn drain(&mut self) -> std::vec::Drain<'_, DeviceEvent> {
        {
            let mut queue = self.pending.0.lock().expect("platform input");
            if !queue.is_empty() {
                std::mem::swap(&mut self.batch, &mut *queue);
            }
        }
        self.batch.drain(..)
    }
}

#[cfg(test)]
mod tests {
    use super::{DeviceEvent, Key, SharedInput};

    #[test]
    fn input_queued_by_a_callback_stays_with_its_own_host_and_next_frame() {
        let queue = SharedInput::default();
        let another = SharedInput::default();
        let mut inbox = queue.inbox();
        queue.push(DeviceEvent::Key(Key::W, true));
        queue.push(DeviceEvent::FocusLost);
        let mut events = inbox.drain();
        assert!(matches!(
            events.next(),
            Some(DeviceEvent::Key(Key::W, true))
        ));
        assert!(
            queue.0.try_lock().is_ok(),
            "delivery must release the producer"
        );
        queue.push(DeviceEvent::Key(Key::W, false));
        another.push(DeviceEvent::Key(Key::D, true));
        drop(events);
        let mut next = inbox.drain();
        assert!(matches!(next.next(), Some(DeviceEvent::Key(Key::W, false))));
        assert!(next.next().is_none());
        assert!(matches!(
            another.inbox().drain().next(),
            Some(DeviceEvent::Key(Key::D, true))
        ));
    }

    #[test]
    fn warmed_batches_reuse_both_vectors_and_preserve_order() {
        let queue = SharedInput::default();
        let mut inbox = queue.inbox();
        let mut turn = || {
            queue.push(DeviceEvent::Key(Key::W, true));
            queue.push(DeviceEvent::Key(Key::W, false));
            let mut batch = inbox.drain();
            assert!(matches!(batch.next(), Some(DeviceEvent::Key(Key::W, true))));
            assert!(matches!(
                batch.next(),
                Some(DeviceEvent::Key(Key::W, false))
            ));
            assert!(batch.next().is_none());
        };
        turn();
        turn();
        let ((), work) = thrum_test_support::allocations::count(|| {
            for _ in 0..1024 {
                turn();
            }
        });
        assert_eq!(work.count, 0, "{work:?}");
    }
}
