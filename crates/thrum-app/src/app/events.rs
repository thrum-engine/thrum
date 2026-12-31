//! `winit` `ApplicationHandler` implementation for [`App`].

use super::{
    ActiveEventLoop, App, ApplicationHandler, ControlFlow, CursorGrabMode, DeviceEvent, DeviceId,
    Duration, ElementState, FileWatch, MouseButton, Ordering, PointerEvent, UserEvent, WindowEvent,
    WindowGame, WindowId, file_watch, profile_recording, raw_mouse, window_mode,
};

impl<G: WindowGame + 'static> ApplicationHandler<UserEvent> for App<G> {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let wake = self.wake.clone();
        if let Err(error) = self.prepare(event_loop, &wake) {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn user_event(&mut self, event_loop: &ActiveEventLoop, event: UserEvent) {
        if self.qualification_report.is_some() || self.render_stopped.load(Ordering::Acquire) {
            event_loop.exit();
            return;
        }
        match event {
            UserEvent::ExtentCaptured => {
                self.run_deadline = None;
                event_loop.exit();
                return;
            }
            UserEvent::ExtentResize([width, height]) => {
                if let Some(window) = &self.window {
                    window.set_min_inner_size(None::<winit::dpi::LogicalSize<u32>>);
                    let _ = window.request_inner_size(winit::dpi::LogicalSize::new(width, height));
                }
            }
            UserEvent::DeviceLost(generation) => {
                let result = self.device_lost(generation).and_then(|()| {
                    if self.poll_render()? && self.presented < self.target_frames {
                        self.admit_recovery()?;
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    self.error = Some(error);
                    event_loop.exit();
                    return;
                }
            }
            UserEvent::DisplayTarget {
                target,
                callback,
                number,
            } => {
                let Some(number) = self.schedule.drawn_refresh(
                    number,
                    self.display_tick,
                    self.makes_pictures_up(),
                ) else {
                    return;
                };
                let observed_period = target - callback;
                let fixed_period = self.schedule.fixed_period();
                let period = fixed_period
                    .or(self.schedule.refresh_period())
                    .unwrap_or(observed_period);
                let interval = {
                    let mut account = self.refresh_account.lock().expect("refresh account lock");
                    account.set_fixed_rate(fixed_period.is_some());
                    account.callback(target, period)
                };
                self.display_tick = number;
                self.schedule.note_refresh(
                    fixed_period.unwrap_or(observed_period),
                    &mut self.governor_display,
                );
                self.profile.set_available(self.recovery.ready());
                if let Ok(timestamp) = Duration::try_from_secs_f64(callback) {
                    self.profile.callback(timestamp);
                }
                self.profile.publish(
                    self.game.controls_mut(),
                    self.origin.elapsed(),
                    self.display_link_callbacks as u64,
                    self.presented as u64,
                    false,
                );
                self.sync_panel();
                if let Some(check) = &mut self.rate_check {
                    let mut account = self.refresh_account.lock().expect("refresh account lock");
                    if check.step(callback, self.presented > 0, &mut account) {
                        drop(account);
                        event_loop.exit();
                        return;
                    }
                }
                if let Some(pan) = &mut self.qualification {
                    let result = self
                        .panel
                        .as_mut()
                        .ok_or_else(|| "panel missing".to_owned())
                        .and_then(|panel| pan.step(panel, self.game.controls_mut()));
                    match result {
                        Ok(done) => {
                            if let Some((start, length)) = pan.measured_interval() {
                                self.refresh_account
                                    .lock()
                                    .expect("refresh account lock")
                                    .measure(start, length);
                            }
                            if let Err(error) = self.controls_edited() {
                                self.error = Some(error);
                                event_loop.exit();
                                return;
                            }
                            if done {
                                self.qualification_report = Some(self.finish());
                                event_loop.exit();
                                return;
                            }
                        }
                        Err(error) => {
                            self.error = Some(error);
                            event_loop.exit();
                            return;
                        }
                    }
                }
                self.display_target = Some(target);
                self.target_sequence = self.target_sequence.saturating_add(1);
                self.refresh_display_record();
                if let Some(ticks) = &mut self.transition_ticks
                    && let Err(error) = ticks.record(
                        self.target_sequence,
                        number,
                        callback,
                        target,
                        interval,
                        self.render_in_flight.is_some(),
                    )
                {
                    self.error = Some(error.to_string());
                    event_loop.exit();
                    return;
                }
                self.display_link_callbacks += 1;
                self.pending_display_target = true;
                self.edits.request();
            }
            UserEvent::DisplayParametersChanged => {
                self.refresh_monitor_period();
                self.refresh_display_record();
            }
            UserEvent::ThermalState(state) => {
                self.governor_display.thermal = state;
                self.thermal_states[state as usize] = true;
            }
            UserEvent::WorldAdvanced => {
                if let Err(error) = self.reconcile_pause() {
                    self.error = Some(error);
                    event_loop.exit();
                }
                return;
            }
            UserEvent::ControlsEdited => {
                if let Some(panel) = &mut self.panel {
                    panel.apply_edits(self.game.controls_mut());
                    for refused in panel.take_refused() {
                        #[expect(
                            clippy::print_stderr,
                            reason = "a refused panel edit is for the person typing in the panel"
                        )]
                        {
                            eprintln!("{}: control edit refused: {refused}", self.config.name);
                        }
                    }
                }
                if let Err(error) = self.controls_edited() {
                    self.error = Some(error);
                    event_loop.exit();
                }
                return;
            }
            UserEvent::FilesSaved => {
                let kinds = self
                    .watch
                    .as_ref()
                    .map_or_else(Default::default, FileWatch::take);
                if let Err(error) = file_watch::deliver(self, kinds, true) {
                    self.error = Some(error);
                    event_loop.exit();
                }
                return;
            }
            UserEvent::RenderDone => {
                let result = self.poll_render().and_then(|idle| {
                    if idle && self.presented < self.target_frames && !self.recovery.ready() {
                        self.admit_recovery()?;
                    }
                    Ok(())
                });
                if let Err(error) = result {
                    self.error = Some(error);
                    event_loop.exit();
                    return;
                }
            }
        }
        if self.presented >= self.target_frames {
            event_loop.exit();
            return;
        }
        if let Some(window) = &self.window {
            window.request_redraw();
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "pointer deltas are in physical pixels"
    )]
    fn device_event(&mut self, _: &ActiveEventLoop, _: DeviceId, event: DeviceEvent) {
        if self.pointer_grab == CursorGrabMode::Locked
            && let DeviceEvent::MouseMotion { delta } = event
        {
            let delta = [delta.0, delta.1];
            let delta = if self.game.raw_pointer() {
                raw_mouse::movement(delta)
            } else {
                delta
            };
            self.game
                .pointer_event(PointerEvent::Motion(delta.map(|counts| counts as f32)));
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "pointer coordinates are in physical pixels"
    )]
    fn window_event(&mut self, event_loop: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        if self.qualification_report.is_some() || self.render_stopped.load(Ordering::Acquire) {
            return;
        }
        if self.window.as_ref().is_none_or(|window| window.id() != id) {
            return;
        }
        #[cfg(feature = "interface")]
        if self.interface_script.is_some()
            && matches!(
                event,
                WindowEvent::KeyboardInput { .. }
                    | WindowEvent::ModifiersChanged(_)
                    | WindowEvent::CursorMoved { .. }
                    | WindowEvent::CursorLeft { .. }
                    | WindowEvent::MouseInput { .. }
                    | WindowEvent::MouseWheel { .. }
                    | WindowEvent::PinchGesture { .. }
                    | WindowEvent::Touch(_)
            )
        {
            // Scripted contacts already enter these same input handlers.
            // Keep unrelated desk input out of the qualification record.
            return;
        }
        let result = match event {
            WindowEvent::CloseRequested | WindowEvent::Destroyed => self.close(event_loop),
            WindowEvent::Moved(_) => {
                self.refresh_monitor_period();
                Ok(())
            }
            WindowEvent::Resized(size) => {
                self.refresh_monitor_period();
                self.sample_output()
                    .and_then(|_| self.record_held_backing([size.width, size.height]))
            }
            WindowEvent::Occluded(occluded) => self.observe_occlusion(occluded),
            WindowEvent::RedrawRequested => {
                let result = self.draw();
                if self.presented >= self.target_frames {
                    event_loop.exit();
                }
                result
            }
            WindowEvent::KeyboardInput { event, .. } => self.keyboard(&event),
            #[cfg(feature = "interface")]
            WindowEvent::ModifiersChanged(modifiers) if self.game.wants_interface_input() => {
                self.interface_input.modifiers = modifiers.state();
                Ok(())
            }
            #[cfg(feature = "interface")]
            WindowEvent::CursorMoved { position, .. } if self.game.wants_interface_input() => {
                self.interface_cursor([position.x, position.y])
            }
            #[cfg(feature = "interface")]
            WindowEvent::CursorLeft { .. } if self.game.wants_interface_input() => {
                self.interface_cursor_left()
            }
            #[cfg(feature = "interface")]
            WindowEvent::MouseInput { state, button, .. } if self.game.wants_interface_input() => {
                self.interface_mouse(button, state)
            }
            #[cfg(feature = "interface")]
            WindowEvent::MouseWheel { delta, .. } => {
                let event = self.interface_pointer().wheel(delta);
                self.interface_event(event)
            }
            #[cfg(feature = "interface")]
            WindowEvent::PinchGesture { delta, .. } => {
                let event = self.interface_pointer().pinch(delta);
                self.interface_event(event)
            }
            #[cfg(feature = "interface")]
            WindowEvent::Touch(touch) if self.game.wants_interface_input() => {
                let event = self.interface_pointer().touch(touch);
                self.interface_event(event)
            }
            #[cfg(feature = "interface")]
            WindowEvent::Focused(false) if self.game.wants_interface_input() => {
                self.set_pointer_capture(false);
                self.interface_input.release();
                self.interface_input.focus(false);
                self.interface_event(thrum_ui::Event::Interrupted)
            }
            #[cfg(feature = "interface")]
            WindowEvent::Focused(true) => {
                self.interface_input.focus(true);
                Ok(())
            }
            #[cfg(feature = "interface")]
            WindowEvent::Ime(winit::event::Ime::Commit(text)) => {
                self.interface_event(thrum_ui::Event::Text(text, thrum_ui::TextSource::Typed))
            }
            WindowEvent::CursorMoved { position, .. } if self.game.pointer_capture().is_some() => {
                self.game.pointer_event(PointerEvent::Position([
                    position.x as f32,
                    position.y as f32,
                ]));
                Ok(())
            }
            WindowEvent::MouseInput { state, button, .. }
                if self.game.pointer_capture().is_some() =>
            {
                let button = match button {
                    MouseButton::Left => Some(0),
                    MouseButton::Right => Some(1),
                    MouseButton::Middle => Some(2),
                    _ => None,
                };
                if let Some(button) = button {
                    self.game.pointer_event(PointerEvent::Button(
                        button,
                        state == ElementState::Pressed,
                    ));
                }
                Ok(())
            }
            WindowEvent::Focused(false) => {
                self.set_pointer_capture(false);
                self.game
                    .focus_lost()
                    .map(|()| self.input_changed())
                    .map_err(|error| error.to_string())
            }
            _ => Ok(()),
        };
        if let Err(error) = result {
            self.error = Some(error);
            event_loop.exit();
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        if self.render_stopped.load(Ordering::Acquire) {
            return;
        }
        if self.asked.close {
            if let Err(error) = self.close(event_loop) {
                self.error = Some(error);
            }
            return;
        }
        let now = self.origin.elapsed();
        self.profile.publish(
            self.game.controls_mut(),
            now,
            self.display_link_callbacks as u64,
            self.presented as u64,
            false,
        );
        self.sync_panel();
        if let Some(recording) = &mut self.profile_recording
            && let Err(error) = recording.observe(
                now,
                &self.samples,
                self.game.controls(),
                self.panel.as_ref(),
                &profile_recording::Surface {
                    counts: [
                        self.display_link_callbacks as u64,
                        self.callbacks as u64,
                        self.presented as u64,
                    ],
                    acquisitions: self.drawable_acquire_attempts as u64,
                    occluded: self.occluded as u64,
                    timed_out: self.drawable_timeouts as u64,
                    extent: self.surface_extent,
                    scale: self.window.as_ref().map(|window| window.scale_factor()),
                    points: self.window.as_ref().map(|window| {
                        let size = window.inner_size().to_logical::<f64>(window.scale_factor());
                        [size.width, size.height]
                    }),
                },
            )
        {
            self.error = Some(error);
            event_loop.exit();
        }
        let mode_changed = self
            .window_mode
            .as_ref()
            .is_some_and(window_mode::WindowMode::has_pending)
            || self
                .output_mode
                .deadline()
                .is_some_and(|deadline| now >= deadline);
        if mode_changed && let Err(error) = self.sample_output() {
            self.error = Some(error);
            event_loop.exit();
        }
        let first_submission = match self.check_first_submission(now) {
            Ok(at) => at,
            Err(error) => {
                self.error = Some(error);
                event_loop.exit();
                return;
            }
        };
        let mut placement = None;
        if let (Some(background), Some(window)) = (self.placement.unattended(), &self.window) {
            match background.settled(window) {
                Ok(deadline) => {
                    placement = deadline.map(|at| at.saturating_duration_since(self.origin));
                }
                Err(error) => {
                    self.error = Some(error);
                    event_loop.exit();
                }
            }
        }
        let refresh = (self.profile.is_enabled() || self.profile_recording.is_some())
            .then_some(now + Duration::from_millis(250))
            .into_iter()
            .chain(self.output_mode.deadline())
            .chain(placement)
            .chain(first_submission)
            .min();
        event_loop.set_control_flow(refresh.map_or(ControlFlow::Wait, |at| {
            ControlFlow::WaitUntil(self.origin + at)
        }));
        if self.window.is_some()
            && self.render.is_some()
            && let Some(deadline) = self.run_deadline
        {
            if self.origin.elapsed() >= deadline {
                self.error = Some(self.deadline_error());
                event_loop.exit();
            } else {
                event_loop.set_control_flow(ControlFlow::WaitUntil(
                    self.origin + refresh.map_or(deadline, |at| at.min(deadline)),
                ));
            }
        }
    }
}
