//! Observations alongside admitted inputs. Never part of the authority, history or packet.
use crate::__derive::PadReading;
use crate::TestGame;
#[cfg(all(
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
use crate::game::observation::{Contact, Layout};
use crate::game::observation::{Observation, ScreenEvent};

#[cfg(feature = "dev")]
impl ScreenEvent {
    pub(in crate::game) fn pad_reading(&self) -> Option<PadReading> {
        if let Self::Pad {
            connected,
            buttons,
            axes,
        } = *self
        {
            Some(PadReading {
                connected,
                buttons,
                axes,
            })
        } else {
            None
        }
    }
}

pub(in crate::game) struct Queues {
    empty: bool,
    replies: usize,
    scene_pending: bool,
}

impl TestGame {
    pub(in crate::game) fn queues_before_frame(&mut self) -> Option<Queues> {
        self.session.record().recording.as_ref()?;
        Some(Queues {
            empty: self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox
                .get_mut()
                .is_empty(),
            replies: self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .replies
                .get_mut()
                .len(),
            scene_pending: self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .requested_scene
                .get_mut()
                .is_some(),
        })
    }

    pub(in crate::game) fn observe_frame_outputs(&mut self, before: &Queues, pause: Option<bool>) {
        let command = if before.empty {
            self.screens
                .active_mut()
                .primary_mut()
                .submission
                .outbox
                .get_mut()
                .front()
                .map(|message| message.player().seat())
        } else {
            None
        };
        let scene = !before.scene_pending
            && self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .requested_scene
                .get_mut()
                .is_some();
        let replies = before.replies
            ..self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .replies
                .get_mut()
                .len();
        if command.is_some() || scene || !replies.is_empty() || pause.is_some() {
            self.observe_input(|| ScreenEvent::Queued {
                command,
                replies,
                scene,
                pause,
                hold: None,
            });
        }
    }

    pub(in crate::game) fn observe_input(&mut self, event: impl FnOnce() -> ScreenEvent) {
        self.observe_input_at(0, event);
    }

    /// Keep an event of the device of one person at this machine.
    pub(in crate::game) fn observe_input_at(
        &mut self,
        place: usize,
        event: impl FnOnce() -> ScreenEvent,
    ) {
        if self.session.record().recording.is_some() {
            let time = f64::from(self.screens.active().primary().seconds);
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            let time = if self.session.services().hosted {
                self.screens.active().primary().observed.as_secs_f64()
            } else {
                time
            };
            #[cfg(feature = "dev")]
            if self.session.record().trace_live.is_some()
                && self.session.record().screen_events.len()
                    >= crate::game::recording::live::MAX_PENDING
            {
                self.session
                    .record_mut()
                    .screen_events
                    .drain(..crate::game::recording::live::MAX_PENDING / 2);
            }
            self.session.record_mut().screen_events.push(Observation {
                time,
                place,
                event: event(),
            });
        }
    }

    /// Paint already holds the display lock. The only possible event
    /// between the sampled draw and its paint is the frame's queued effects.
    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(in crate::game) fn observe_layout(&mut self, measured: Layout) {
        let draw = self
            .session
            .record_mut()
            .screen_events
            .iter_mut()
            .rev()
            .map(|entry| &mut entry.event)
            .find(|event| !matches!(event, ScreenEvent::Queued { .. }));
        if let Some(ScreenEvent::Draw { layout, .. }) = draw {
            *layout = Some(measured);
        }
    }

    pub(in crate::game) fn observe_pad(&mut self, place: usize, reading: PadReading) {
        if self
            .screens
            .active_mut()
            .primary_mut()
            .input
            .at(place)
            .pad
            .raw
            != reading
        {
            self.observe_input_at(place, || ScreenEvent::Pad {
                connected: reading.connected,
                buttons: reading.buttons,
                axes: reading.axes,
            });
        }
    }
}

#[cfg(all(
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
impl ScreenEvent {
    pub(in crate::game) fn from_interface(
        event: &thrum_ui::Event<thrum_app::KeyCode>,
        key: impl Fn(thrum_app::KeyCode) -> Option<crate::Key>,
    ) -> Option<Self> {
        use thrum_ui::{Contact as C, Event as E};
        let spatial = |contact: &C<_>| match contact {
            C::Pointer(id) => Some(Contact::Pointer(*id)),
            C::Touch(id) => Some(Contact::Touch(*id)),
            C::Key(_) => None,
        };
        Some(match event {
            E::Press {
                contact: C::Key(code),
                ..
            } => Self::Key(format!("{:?}", key(*code)?), true),
            E::Release(C::Key(code), _) | E::Cancel(C::Key(code)) => {
                Self::Key(format!("{:?}", key(*code)?), false)
            }
            E::Press {
                contact,
                position: Some(at),
                ..
            } => Self::Down(spatial(contact)?, *at),
            E::Move(contact, at) => Self::Move(spatial(contact)?, *at),
            E::Release(contact, at) => Self::Up(spatial(contact)?, *at),
            E::Cancel(contact) => Self::Cancel(spatial(contact)?),
            E::Hover(at) => Self::Hover(*at),
            E::Scroll(at, by) => Self::Scroll(*at, *by),
            E::Pinch(at, times) => Self::Pinch(*at, *times),
            E::Interrupted => Self::Interrupted,
            E::Text(..) | E::Ask(_) | E::Repeat(_) | E::Press { .. } => return None,
        })
    }
}
