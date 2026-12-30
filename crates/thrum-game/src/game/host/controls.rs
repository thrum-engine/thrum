//! Bind the local harness and visible viewers to a session's input sampler.
#[cfg(not(thrum_flat))]
use crate::frame::input as frame_input;
use crate::{
    Action, Actions, Aim, Button, Player, TestGame,
    frame::aim::LiveLook,
    game::{Steering, TestPlayer},
};
impl TestGame {
    /// Sample the devices of everybody who plays at this machine, which is in no match.
    pub(in crate::game) fn poll_devices(&mut self) {
        let first = self.first_here();
        let input = &self.screens.active().primary().input;
        if input.speaks() {
            self.session
                .controls_mut()
                .sampler
                .poll_devices(first, input);
        }
        for friend in &input.friends {
            if friend.input.speaks() {
                self.session
                    .controls_mut()
                    .sampler
                    .poll_devices(friend.player, &friend.input);
            }
        }
    }

    #[cfg_attr(
        not(feature = "multiplayer"),
        expect(
            clippy::unused_self,
            reason = "only a match must refuse locally authored paused gameplay input"
        )
    )]
    fn accepts_match_action(&self) -> bool {
        #[cfg(feature = "multiplayer")]
        if self.session.network().match_screen.is_some() {
            return !self.session.world().state().paused();
        }
        true
    }

    fn local_controls(&mut self) -> TestPlayer<'_> {
        #[cfg(feature = "multiplayer")]
        if self.session.network().match_screen.is_some() {
            return match self.my_player() {
                Ok(player) => self.player(player),
                Err(_) => TestPlayer::new(None, Player::FIRST),
            };
        }
        self.player(self.first_here())
    }

    /// Whether recorded hands move this game's players, whatever this machine's devices do.
    pub(crate) fn is_playing_back(&self) -> bool {
        #[cfg(feature = "dev")]
        if self.is_carrying() {
            return true;
        }
        self.session.replaying()
    }

    /// Where this screen's player looks now, ahead of the tick that will admit it. A camera reads
    /// it to turn in the picture the hand moves in.
    ///
    /// The mouse, stick or finger turns it, unless a test or a linked tool steers the action. A
    /// replay, whose screen has no device, shows the look its last tick admitted.
    pub(crate) fn live_look(&self, look: &LiveLook) -> Aim {
        #[cfg(feature = "multiplayer")]
        let player = self.my_player().ok();
        #[cfg(not(feature = "multiplayer"))]
        let player = Some(
            self.screens
                .active()
                .primary()
                .player
                .unwrap_or(Player::FIRST),
        );
        let on_device = || look.on_device(&self.screens.active().primary().input);
        let Some(player) = player else {
            return on_device();
        };
        #[cfg(feature = "dev")]
        let linked = self.linked_look(player, look.map, look.field);
        #[cfg(not(feature = "dev"))]
        let linked: Option<Aim> = None;
        linked
            .or_else(|| {
                self.session
                    .controls()
                    .sampler
                    .steered(player, look.map, look.field)
            })
            .or_else(|| {
                (!self.screens.active().primary().input.speaks() || self.is_playing_back())
                    .then(|| {
                        self.session
                            .world()
                            .state()
                            .players
                            .input
                            .look(player, look.map, look.field)
                    })
                    .flatten()
            })
            .unwrap_or_else(on_device)
            .within(look.limits)
    }

    #[cfg(not(thrum_flat))]
    pub(in crate::game) fn project_looks(&mut self, viewer: usize) {
        let mut turns = std::mem::take(&mut self.screens.active_mut().viewers_mut()[viewer].turns);
        turns.clear();
        #[cfg(feature = "multiplayer")]
        let player = self.my_player().ok();
        #[cfg(not(feature = "multiplayer"))]
        let player = Some(
            self.screens
                .active()
                .primary()
                .player
                .unwrap_or(Player::FIRST),
        );
        let player = if viewer == 0 {
            player
        } else {
            self.screens.active().viewers()[viewer].player
        };
        if let Some(player) = player {
            let maps = &self.session.world().state().players.input;
            let sampler = &self.session.controls().sampler;
            let replay = self.is_playing_back();
            for map in maps.actions() {
                for field in map.fields {
                    let current = maps.look(player, map.name, field.name);
                    let steered = sampler.steered(player, map.name, field.name);
                    #[cfg(feature = "dev")]
                    let linked = self.linked_look(player, map.name, field.name);
                    #[cfg(not(feature = "dev"))]
                    let linked = None;
                    let chosen = linked.or(steered);
                    if chosen.is_some() || current.is_some() {
                        turns.push(frame_input::ViewTurn {
                            map: map.name,
                            field: field.name,
                            chosen,
                            current,
                            replay,
                        });
                    }
                }
            }
        }
        self.screens.active_mut().viewers_mut()[viewer].turns = turns;
    }
}

impl TestGame {
    /// Supply input for one current or joining player. Input for a departed player is ignored.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// let mut peer = game.player(Player::FIRST);
    /// peer.press(Controls::JUMP);
    /// ```
    pub fn player(&mut self, player: Player) -> TestPlayer<'_> {
        let current = if self.session.controls().inputs.roster.is_empty() {
            self.session
                .world()
                .state()
                .players
                .roster
                .get(player)
                .is_some()
        } else {
            self.input_roster().get(player).is_some()
        };
        TestPlayer::new(
            current.then_some(&mut self.session.controls_mut().sampler),
            player,
        )
    }

    /// Hold the first player's button until released.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.hold(Controls::JUMP);
    /// ```
    pub fn hold<A: Actions>(&mut self, action: Action<A, Button>) {
        if self.accepts_match_action() {
            self.local_controls().hold(action);
        }
    }

    /// Release the first player's button.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.release(Controls::JUMP);
    /// ```
    pub fn release<A: Actions>(&mut self, action: Action<A, Button>) {
        self.local_controls().release(action);
    }

    /// Press the first player's button for the next tick.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.press(Controls::JUMP);
    /// ```
    pub fn press<A: Actions>(&mut self, action: Action<A, Button>) {
        if self.accepts_match_action() {
            self.local_controls().press(action);
        }
    }

    /// Supply the first player's direction, axis, heading or aim.
    ///
    /// An axis takes a number. A stick takes a `Stick` such as `Stick::RIGHT`, a `Vec2` or an
    /// `(x, y)` pair. A heading takes a `Heading` or an `Angle`. An aim takes an `Aim` or a
    /// `(yaw, pitch)` pair of angles, and stops at its pitch limits.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.steer(Controls::MOVE_X, 1);
    /// ```
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Pilot {
    /// #     #[bind(Keys::WASD)] walk: Stick,
    /// # }
    /// # fn read(_: Inputs<'_, Pilot>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.steer(Pilot::WALK, Stick::RIGHT);
    /// game.steer(Pilot::WALK, vec2(0, 1));
    /// ```
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Walk {
    /// #     #[bind(Mouse::look())] look: Aim,
    /// # }
    /// # fn read(_: Inputs<'_, Walk>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.steer(Walk::LOOK, (Angle::degrees(90), Angle::degrees(-20)));
    /// ```
    pub fn steer<A: Actions, T: Steering<V>, V>(&mut self, action: Action<A, T>, value: V) {
        if self.accepts_match_action() {
            self.local_controls().steer(action, value);
        }
    }

    /// Lose a number of consecutive frames from the first player.
    ///
    /// ```
    /// # use thrum::prelude::*;
    /// # #[derive(Actions)] struct Controls {
    /// #     #[bind(Key::Space)] jump: Button,
    /// #     #[bind(Keys::A_D)] move_x: Axis,
    /// # }
    /// # fn read(_: Inputs<'_, Controls>) {}
    /// # let mut game = Game::new("Arena").scene(|scene: &mut Scene| scene.rules(read)).test().unwrap();
    /// game.stall_input(2);
    /// ```
    pub fn stall_input(&mut self, ticks: u64) {
        self.local_controls().stall_input(ticks);
    }
}
