//! One published picture, visited in local seat order. A screen follows its
//! player's full identity when somebody leaves and the remaining places shift.

use super::{GameDefinition, Presentation, TestGame};
use crate::frame::{ViewRect, ViewerScreen, input::Friend};

impl Presentation {
    /// Screen time advances once per picture, including pictures that reuse
    /// a publication while the rules own the world.
    fn advance_input(&mut self, dt: f32) {
        let window = &mut self.viewers[0];
        window.input.turn_sticks(dt);
        #[cfg(feature = "dev")]
        window.input.reads.clear();
        window.seats.seating.pass(dt);
    }

    /// Transfer the window devices and pending queues to the next active
    /// player. Keep that player's camera, event cursors, focus and `Screen<T>`.
    pub(super) fn pass_window(&mut self, next: crate::Player) {
        let Some(at) = self.viewers.iter().position(|v| v.player == Some(next)) else {
            return;
        };
        if at == 0 {
            return;
        }
        let mut arriving = self.viewers.remove(at);
        let departing = &mut self.viewers[0];
        std::mem::swap(&mut arriving.input, &mut departing.input);
        std::mem::swap(&mut arriving.seats, &mut departing.seats);
        std::mem::swap(&mut arriving.submission, &mut departing.submission);
        std::mem::swap(&mut arriving.speaker, &mut departing.speaker);
        arriving.test_window = departing.test_window;
        arriving.viewer = 0;
        *departing = arriving;
    }

    pub(super) fn screen_count(&self, definition: &GameDefinition) -> usize {
        let world = &self.published.current;
        let scene = world.context.stage.scene;
        let view = &definition.views[scene];
        let split = view.players && view.split.per_player;
        if split {
            1 + self.viewers[0].input.friends.len()
        } else {
            1
        }
    }

    pub(super) fn eye(&self) -> &ViewerScreen {
        // At the first sample, extraction can precede seating the new players.
        #[cfg(thrum_play)]
        if let Some(eye) = self.viewers.get(self.eye_index) {
            return eye;
        }
        &self.viewers[0]
    }

    pub(super) fn seat_viewers(&mut self, definition: &GameDefinition) {
        let count = self.screen_count(definition);
        let world = &self.published.current;
        let scene = world.context.stage.scene;
        let view = &definition.views[scene];
        debug_assert!(count <= 4);
        for at in 1..count {
            let player = self.viewers[0].input.friends[at - 1].player;
            let previous = self.viewers[at..]
                .iter()
                .position(|v| v.player == Some(player));
            if let Some(offset) = previous {
                self.viewers.swap(at, at + offset);
            } else {
                let mut screen = ViewerScreen::default();
                screen.player = Some(player);
                #[cfg(not(thrum_flat))]
                screen.figures.know(&definition.assets, &definition.art);
                for setting in &self.local_settings {
                    setting.install(&mut screen);
                }
                if let Some(events) = &self.frames_events {
                    let tick = world.page.id().tick;
                    let before = events.counts_through(tick.checked_sub(1));
                    for callback in &definition.frames[scene] {
                        callback.enter_scene(&mut screen, tick, &before);
                    }
                }
                self.viewers.insert(at, screen);
            }
            let (primary, others) = self.viewers.split_first_mut().expect("primary screen");
            let screen = &mut others[at - 1];
            screen.viewer = at;
            screen.seats.seating.clone_from(&primary.seats.seating);
            screen.submission.outbox_closed = primary.submission.outbox_closed;
            if screen.shown_scene != Some(world.context.stage.scene_entry) {
                screen.set_value(view.context);
                *screen.interface.get_mut() = crate::frame::ui::Interface::default();
            }
        }
        self.viewers.truncate(count);
    }

    fn lend_hands(&mut self, friends: &mut [Friend]) {
        for (screen, friend) in self.viewers[1..].iter_mut().zip(friends) {
            debug_assert_eq!(screen.player, Some(friend.player));
            std::mem::swap(&mut screen.input, &mut friend.input);
        }
    }

    /// The window owns connected devices between pictures. During the
    /// callbacks only the corresponding viewer can advance each device.
    fn release_hands(&mut self) -> Vec<Friend> {
        if self.viewers.len() == 1 {
            return Vec::new();
        }
        let mut friends = std::mem::take(&mut self.viewers[0].input.friends);
        self.lend_hands(&mut friends);
        friends
    }
    fn return_hands(&mut self, mut friends: Vec<Friend>) {
        if friends.is_empty() {
            return;
        }
        self.lend_hands(&mut friends);
        self.viewers[0].input.friends = friends;
    }
}

impl TestGame {
    pub(super) fn draw_viewers(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
        lend: impl FnOnce(&mut [ViewerScreen]),
    ) -> crate::Result<f32> {
        self.presentation.advance_input(dt);
        self.presentation.seat_viewers(&self.definition);
        lend(&mut self.presentation.viewers);
        let friends = self.presentation.release_hands();
        let drawn = self.visit_viewers(dt, sample_alpha, viewport);
        self.presentation.return_hands(friends);
        drawn
    }

    fn visit_viewers(
        &mut self,
        dt: f32,
        sample_alpha: Option<f32>,
        viewport: Option<[f32; 2]>,
    ) -> crate::Result<f32> {
        let world_is_theirs = self.changes_the_world();
        let count = self.presentation.viewers.len();
        let full = ViewRect::pixels(viewport.or(self.presentation.viewers[0].test_window));
        let mut alpha = None;
        for viewer in 0..count {
            #[cfg(not(thrum_flat))]
            if self.session.world.present().is_some() {
                self.project_looks(viewer);
            }
            let screen = &mut self.presentation.viewers[viewer];
            screen.rectangle = ViewRect::for_player(full, count, viewer);
            if self.session.world.present().is_some() {
                screen
                    .submission
                    .asked_options
                    .get_mut()
                    .clone_from(&self.session.inputs.settings);
            }
            let area = if count == 1 {
                viewport
            } else {
                Some(screen.rectangle.size())
            };
            let mut driver = self.driver();
            driver.viewer = viewer;
            let drawn = driver.render(dt, sample_alpha, area, world_is_theirs && viewer == 0)?;
            alpha.get_or_insert(drawn);
        }
        if self.session.world.present().is_some() {
            self.gather_submissions();
        }
        Ok(alpha.expect("primary screen"))
    }

    /// Requests are admitted in seat order, preserving the player that
    /// produced each message. Only the primary owns files and world settings.
    pub(super) fn gather_submissions(&mut self) {
        let Some((primary, others)) = self.presentation.viewers.split_first_mut() else {
            return;
        };
        let destination = &mut primary.submission;
        let mut switches = smallvec::SmallVec::<[_; 3]>::new();
        for other in others {
            let requests = &mut other.submission;
            destination
                .replies
                .get_mut()
                .append(requests.replies.get_mut());
            destination
                .outbox
                .get_mut()
                .append(requests.outbox.get_mut());
            if let Some(intent) = requests.requested_scene.get_mut().take() {
                destination.requested_scene.get_mut().get_or_insert(intent);
            }
            primary
                .seats
                .wishes
                .get_mut()
                .append(other.seats.wishes.get_mut());
            if let Some(pause) = requests.requested_pause.take() {
                other.input.paused(pause);
                switches.push((other.player.expect("local seat"), pause));
            }
        }
        for (player, pause) in switches {
            self.request_pause_for(player, crate::runtime::PauseAsk::Switch(pause));
        }
    }
}
