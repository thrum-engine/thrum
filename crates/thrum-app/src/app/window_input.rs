//! Input admitted to the ordinary window and to its window-addressed proof scripts.

use super::{App, WindowGame};
#[cfg(feature = "interface")]
use crate::KeyResponse;
use crate::{KeyCode, PointerEvent};
#[cfg(feature = "interface")]
use thrum_ui::Event;
use winit::{
    event::{ElementState, KeyEvent},
    keyboard::PhysicalKey,
    window::CursorGrabMode,
};

impl<G: WindowGame + 'static> App<G> {
    pub(super) fn apply_pointer_capture(&mut self) {
        let Some(capture) = self.game.pointer_capture() else {
            return;
        };
        self.set_pointer_capture(capture);
    }

    /// Do what the game and its player ask of the pointer and the window.
    pub(super) fn follow_player(&mut self) {
        self.apply_pointer_capture();
        self.follow_window_ask();
    }

    /// Tell the game how its window stands, and do what its player asks of it.
    fn follow_window_ask(&mut self) {
        let Some(native) = &self.window_mode else {
            return;
        };
        // A window an unattended run opened stays where it was put.
        let full_screen = self
            .placement
            .unattended()
            .is_none()
            .then(|| native.fullscreen());
        let state = crate::WindowState {
            full_screen,
            paces: self.schedule.panel_hz() > 60.5 && self.config.mac_frame_rate.is_none(),
            // Pictures are made up in the light of a screen that can show more than white.
            makes_up: self.schedule.offers_make_up(self.surface_format)
                && self.config.mac_frame_rate.is_none(),
            closes: true,
        };
        let ask = self.game.window_ask();
        let paces = (self.asked.sixty, self.asked.make_up) != (ask.sixty, ask.make_up);
        self.asked.sixty = ask.sixty;
        self.asked.make_up = ask.make_up;
        self.asked.close = ask.close;
        // The window moves between the two for a while, and is neither.
        if !self.output_mode.held() {
            if self.told != Some(state) {
                self.told = Some(state);
                self.game.window_is(state);
            } else if self.asked.full_screen != ask.full_screen {
                self.asked.full_screen = ask.full_screen;
                if ask.full_screen.is_some() && ask.full_screen != full_screen {
                    native.toggle();
                }
            }
        }
        if paces {
            self.ask_for_rate();
        }
    }

    /// Letters go to the field a player writes in, and the key they are on to the rest.
    pub(super) fn keyboard(&mut self, event: &KeyEvent) -> Result<(), String> {
        #[cfg(feature = "interface")]
        if self.game.wants_interface_input()
            && let Some(text) = self.interface_input.text(event)
        {
            self.interface_event(text)?;
        }
        let PhysicalKey::Code(code) = event.physical_key else {
            return Ok(());
        };
        let unattended = self.placement.unattended().is_some();
        KeyCode::from_winit(code).map_or(Ok(()), |code| {
            self.window_key(code, event.state, event.repeat, unattended)
        })
    }

    pub(super) fn window_key(
        &mut self,
        code: KeyCode,
        state: ElementState,
        repeat: bool,
        unattended: bool,
    ) -> Result<(), String> {
        if code == KeyCode::KeyR && !self.recovery.ready() {
            if self.recovery.failed() && state == ElementState::Pressed && !repeat {
                self.recovery.retry().and_then(|()| {
                    self.refresh_title();
                    if let Some(window) = &self.window {
                        window.request_redraw();
                    }
                    self.admit_recovery()
                })
            } else {
                Ok(())
            }
        } else if code == KeyCode::KeyR && self.surface_configuration_error.is_some() {
            if state == ElementState::Pressed && !repeat {
                self.invalidate_surface()
            } else {
                Ok(())
            }
        } else if self
            .game
            .shortcut_key(code, state == ElementState::Pressed, repeat)
        {
            self.input_changed();
            Ok(())
        } else if self.window_interface_input() {
            #[cfg(feature = "interface")]
            let result = self
                .interface_input
                .key(&mut self.game, code, state, repeat, unattended)
                .map_or(Ok(()), |event| self.interface_event(event));
            #[cfg(not(feature = "interface"))]
            let result = {
                let _ = unattended;
                Ok(())
            };
            result
        } else if code == KeyCode::KeyP && self.game.world().is_some() {
            if state == ElementState::Pressed && !repeat {
                self.pause.request(!self.pause.desired());
                self.game.observe_paused(self.pause.desired());
                self.sync_panel();
                self.reconcile_pause()
            } else {
                Ok(())
            }
        } else {
            self.set_key(code, state == ElementState::Pressed)
        }
    }

    pub(super) fn set_pointer_capture(&mut self, capture: bool) {
        let mode = if capture {
            CursorGrabMode::Locked
        } else {
            CursorGrabMode::None
        };
        if self.pointer_grab == mode {
            return;
        }
        let Some(window) = &self.window else { return };
        if capture && (self.placement.unattended().is_some() || !window.has_focus()) {
            return;
        }
        if window.set_cursor_grab(mode).is_ok() {
            window.set_cursor_visible(!capture);
            self.pointer_grab = mode;
            self.game.pointer_event(PointerEvent::Captured(capture));
        }
    }
}

#[cfg(feature = "interface")]
impl<G: WindowGame + 'static> App<G> {
    pub(super) fn interface_event(&mut self, event: Event<KeyCode>) -> Result<(), String> {
        let reply = self
            .game
            .interface_input(event, self.origin.elapsed())
            .map_err(|error| error.to_string())?;
        super::interface::flush_clipboard_copy(&mut self.game);
        match reply {
            KeyResponse::Ignored => Ok(()),
            KeyResponse::Edited => self.controls_edited(),
            KeyResponse::Input => {
                self.input_changed();
                Ok(())
            }
        }
    }

    pub(super) fn speak(&mut self) -> Result<(), String> {
        super::interface::flush_clipboard_copy(&mut self.game);
        let Some(window) = self.window.clone() else {
            return Ok(());
        };
        let shown = self
            .presented_output
            .map(|shown| shown.output.output_extent);
        for ask in self.interface_input.speak(&mut self.game, &window, shown) {
            self.interface_event(Event::Ask(ask))?;
        }
        Ok(())
    }

    pub(super) fn interface_pointer(&mut self) -> super::interface::Pointer<'_> {
        self.interface_input
            .pointer(self.window.as_deref(), self.presented_output)
    }

    pub(super) fn interface_cursor(&mut self, point: [f64; 2]) -> Result<(), String> {
        for event in self.interface_pointer().cursor(point) {
            self.interface_event(event)?;
        }
        Ok(())
    }

    pub(super) fn interface_cursor_left(&mut self) -> Result<(), String> {
        if self.interface_input.dragging() {
            self.interface_cursor([-1e6; 2])?;
        }
        self.interface_input.leave();
        Ok(())
    }

    pub(super) fn interface_mouse(
        &mut self,
        button: winit::event::MouseButton,
        state: ElementState,
    ) -> Result<(), String> {
        let event = self.interface_pointer().mouse(button, state);
        self.interface_event(event)
    }

    pub(super) fn step_interface_script(&mut self) -> Result<(), String> {
        let Some(mut script) = self.interface_script.take() else {
            return Ok(());
        };
        let result = self.run_interface_step(&mut script);
        self.interface_script = Some(script);
        result
    }

    fn run_interface_step(
        &mut self,
        script: &mut super::interface_script::Script,
    ) -> Result<(), String> {
        use super::{interface_script::Action, messages::RenderJob};
        use thrum_ui::Contact;

        let Some(step) = script.ready(self.presented, self.origin, || {
            self.game.interface_witness()
        })?
        else {
            return Ok(());
        };
        match step.action {
            Action::Key {
                code,
                state,
                command,
                repeat,
            } => {
                self.interface_input
                    .modifiers
                    .set(winit::keyboard::ModifiersState::SUPER, command);
                self.window_key(code, state, repeat, true)?;
            }
            Action::Cursor(point) => self.interface_cursor(point)?,
            Action::Button(state) => {
                self.interface_mouse(winit::event::MouseButton::Left, state)?;
            }
            Action::Touch { point, id, state } => {
                let contact = Contact::Touch(id);
                self.interface_event(if state == ElementState::Pressed {
                    Event::Press {
                        contact,
                        position: Some(point),
                        intent: None,
                    }
                } else {
                    Event::Release(contact, Some(point))
                })?;
            }
            Action::Recover => {
                self.render
                    .as_ref()
                    .ok_or("render worker missing")?
                    .try_send(RenderJob::LoseForInterfaceProof)
                    .map_err(|_| "render worker refused the scripted device loss")?;
                self.render_in_flight = Some(0);
            }
            Action::Observe | Action::Checkpoint => {}
        }
        script.record(step, self.presented, self.recovery.active, || {
            self.game.interface_witness()
        })
    }
}
