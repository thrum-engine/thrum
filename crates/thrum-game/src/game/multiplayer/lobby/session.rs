//! Offer the lobby its current seats and admit the choices it returned.
use super::super::{MatchScreen, closing::CloseReason};
use super::{Entry, Lobby, LobbyCheckpoint, Panel, ReadyMarks, Sample, setup};
use crate::{
    Error, Result, TestGame,
    runtime::{Value, ValueRef},
};
use std::{any::TypeId, sync::Arc};
use thrum_network::session::Refusal;

impl TestGame {
    #[cfg(thrum_play)]
    pub(in crate::game) fn return_to_solo_lobby(&mut self) {
        let abandoned = self.session.network_mut().leave_screen();
        #[cfg(not(feature = "dev"))]
        drop(abandoned);
        self.screens.active_mut().primary_mut().player = self.players().iter().next();
        self.screens
            .active_mut()
            .primary_mut()
            .submission
            .match_saves = crate::save::params::ScreenSaveAccess::default();
        self.screens
            .active_mut()
            .primary_mut()
            .set_value(Panel::default());
        #[cfg(feature = "dev")]
        self.clear_match_dev_state(abandoned);
    }

    /// Press Start in the standard lobby. The scene request is admitted on the match clock.
    ///
    /// # Errors
    /// The local screen is not allowed to start this match, or the lobby is not running.
    ///
    /// ```
    /// fn start(game: &mut thrum::TestGame) -> thrum::Result { game.start() }
    /// ```
    pub fn start(&mut self) -> Result {
        if self.session.network().match_screen.is_some() && self.in_scene::<Lobby>() {
            return self.screen().click("Start");
        }
        Err(Error::invalid(
            "start match",
            "a match lobby is not running here",
        ))
    }

    /// Press Continue in a lobby with a compatible host checkpoint.
    ///
    /// # Errors
    /// The local player cannot start the match or the lobby has no usable save.
    ///
    /// ```
    /// fn resume(game: &mut thrum::TestGame) -> thrum::Result { game.continue_saved() }
    /// ```
    pub fn continue_saved(&mut self) -> Result {
        self.screen().click("Continue")
    }

    pub(in crate::game) fn prepare_lobby_picture(&mut self) {
        if !self.in_scene::<Lobby>() {
            return;
        }
        let mut panel = self
            .screens
            .active()
            .primary()
            .setting_clone::<Panel>()
            .unwrap_or_default();
        panel.solo_start = if self.session.network().match_screen.is_none() {
            self.choose_start(panel.setup.value().map_or(&[], std::slice::from_ref))
        } else {
            None
        };
        let required = self
            .definition
            .multiplayer()
            .map_or(1, crate::game::definition::match_rules::Multiplayer::fewest);
        panel.seats = self
            .definition
            .multiplayer()
            .map(crate::game::definition::match_rules::Multiplayer::seat_limit);
        let control = self.match_control();
        panel.local = self
            .session
            .network()
            .match_screen
            .and_then(|_| self.my_player().ok());
        panel.ready = self.resource::<ReadyMarks>().ok();
        let controls = self
            .my_player()
            .is_ok_and(|player| self.controls_lobby(player, &control));
        panel.can_configure = controls || self.session.network().match_screen.is_none();
        let can_start = controls && control.here >= required;
        panel.entry = if !can_start {
            Entry::Unavailable
        } else if self
            .session
            .world()
            .state()
            .resources
            .get::<LobbyCheckpoint>()
            .is_some_and(LobbyCheckpoint::held)
        {
            Entry::Checkpoint
        } else {
            Entry::Fresh
        };
        self.screens.active_mut().primary_mut().set_value(panel);
    }

    pub(in crate::game::multiplayer) fn lobby_orders(
        &mut self,
        orders: &mut Vec<Sample>,
        limit: usize,
    ) {
        if orders.len() < limit
            && let Some(mut panel) = self.screens.active().primary().setting_clone::<Panel>()
            && panel.stage(orders, limit)
        {
            self.screens.active_mut().primary_mut().set_value(panel);
        }
    }

    pub(in crate::game::multiplayer) fn confirm_lobby_setup(&mut self, count: usize) {
        if let Some(mut panel) = self.screens.active().primary().setting_clone::<Panel>() {
            panel.setup.confirm(count);
            self.screens.active_mut().primary_mut().set_value(panel);
        }
    }

    pub(in crate::game) fn admit_solo_lobby_setup(&mut self) {
        let Some(mut panel) = self.screens.active().primary().setting_clone::<Panel>() else {
            return;
        };
        if panel.solo_start.is_some()
            && self
                .screens
                .active_mut()
                .primary_mut()
                .submission
                .requested_scene
                .get_mut()
                .is_some()
            && let Some(setup) = panel.setup.take_solo()
        {
            self.session.controls_mut().inputs.settings.push(setup);
            self.screens.active_mut().primary_mut().set_value(panel);
        }
    }

    pub(in crate::game::multiplayer) fn admit_ready(
        &self,
        ready: bool,
        player: crate::Player,
        input: &mut crate::run::input::TickInputs,
    ) {
        if !self.in_scene::<Lobby>() {
            return;
        }
        let Some(mut marks) = self
            .session
            .world()
            .state()
            .resources
            .get::<ReadyMarks>()
            .cloned()
        else {
            return;
        };
        let pending = input
            .settings
            .iter()
            .position(|value| value.id() == TypeId::of::<ReadyMarks>());
        if let Some(index) = pending {
            marks = input
                .settings
                .remove(index)
                .any()
                .downcast_ref::<ReadyMarks>()
                .expect("typed ready marks")
                .clone();
        }
        marks.0.0[player.seat()] = ready.then_some(player);
        input.settings.push(Arc::new(marks));
    }

    pub(in crate::game::multiplayer) fn lobby_refused(&mut self, reason: Refusal) {
        self.screens.active_mut().primary_mut().set_value(Panel {
            refused: Some(reason),
            ..Panel::default()
        });
        self.session.network_mut().match_screen = Some(MatchScreen::Loading);
        self.session
            .network_mut()
            .connection
            .close(CloseReason::Refused(reason));
    }

    /// A new link may represent a different player. Use the host's values
    /// until this player asks again. No old order can be confirmed here.
    pub(in crate::game::multiplayer) fn lobby_asks_again(&mut self) {
        if let Some(mut panel) = self.screens.active().primary().setting_clone::<Panel>() {
            panel.refused = None;
            panel.setup = setup::Draft::default();
            panel.enter = None;
            panel.ready_requested = None;
            self.screens.active_mut().primary_mut().set_value(panel);
        }
    }

    pub(in crate::game::multiplayer) fn controls_lobby(
        &self,
        player: crate::Player,
        control: &super::super::MatchControl,
    ) -> bool {
        self.has_start() && self.in_scene::<Lobby>() && control.leads(player)
    }

    fn choose_start(&self, setups: &[ValueRef]) -> Option<ValueRef> {
        if let Some(selector) = self.definition.lobby_selector() {
            let kind = selector.setup.kind;
            let state = self.session.world().state();
            let staged = setups
                .iter()
                .rev()
                .find(|value| value.id() == kind)
                .map(Arc::as_ref);
            return selector.pick(staged.or_else(|| state.resources.value(kind))?);
        }
        self.definition.lobby_start()
    }

    fn has_start(&self) -> bool {
        self.definition.lobby_start().is_some() || self.definition.lobby_selector().is_some()
    }

    /// Send a new host setup value through the lobby's ordered input path.
    ///
    /// # Errors
    /// The local player does not control the lobby, or the value is invalid.
    ///
    /// ```
    /// use thrum::{TestGame, prelude::*};
    /// #[derive(Resource)] struct Setup(u32);
    /// fn edit(game: &mut TestGame) -> Result { game.set_setup(Setup(3)) }
    /// # fn main() {}
    /// ```
    pub fn set_setup(&mut self, setup: impl crate::Resource) -> Result {
        let player = self.my_player()?;
        let wire = self
            .definition
            .program()
            .lobby_setup
            .ok_or_else(|| Error::invalid("lobby setup", "the game has no setup"))?;
        if !self.controls_lobby(player, &self.match_control()) || wire.kind != setup.id() {
            return Err(Error::invalid(
                "lobby setup",
                "the local player or setup type does not match the lobby",
            ));
        }
        self.definition
            .program()
            .content
            .check_value(&setup, || wire.name.to_owned())?;
        crate::data::value::check_value(&setup)?;
        let mut panel = self
            .screens
            .active()
            .primary()
            .setting_clone::<Panel>()
            .unwrap_or_default();
        if !panel.setup.offer(setup) {
            return Err(Error::invalid(
                wire.name,
                "the lobby setup exceeds one ordered action",
            ));
        }
        self.screens.active_mut().primary_mut().set_value(panel);
        Ok(())
    }

    pub(in crate::game::multiplayer) fn lobby_destination(
        &self,
        player: crate::Player,
        input: &crate::run::input::TickInputs,
        control: &super::super::MatchControl,
    ) -> Option<ValueRef> {
        if !self.controls_lobby(player, control) {
            return None;
        }
        let required = self
            .definition
            .multiplayer()
            .map_or(1, crate::game::definition::match_rules::Multiplayer::fewest);
        (control.here >= required)
            .then(|| self.choose_start(&input.settings))
            .flatten()
    }
}
