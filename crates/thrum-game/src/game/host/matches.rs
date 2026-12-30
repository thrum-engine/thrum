//! Join a host, a headless match, or a test session to one game handle.
#[cfg(thrum_play)]
use crate::game::multiplayer::courier;
use crate::game::multiplayer::{
    Lobby, MatchScreen, Multiplayer, Pausing, SessionState, closing, lobby, prediction_ticks,
};
mod admission;
mod prediction;
mod service_request;
use std::sync::Arc;

use crate::{Error, Result};
use crate::{Game, NewGame};

pub(in crate::game) mod ahead;
mod drive;
mod guesses;
mod harness;
pub(in crate::game) mod identity;
#[cfg(any(
    target_os = "macos",
    target_os = "linux",
    all(thrum_play, any(target_arch = "wasm32", target_os = "ios"))
))]
pub(in crate::game) mod live;
#[cfg(any(test, target_os = "macos", target_os = "linux"))]
mod shutdown;
mod world;
pub use harness::{Link, Peer, TestMatch, TestMatchSetup, TestService};
pub use prediction::MatchPose;
impl NewGame {
    /// Register the options used when playing in a match.
    ///
    /// ```
    /// use thrum::{Game, Multiplayer, Scene};
    /// let _ = Game::new("Arena").multiplayer(Multiplayer::players(1..=2))
    ///     .scene(|_: &mut Scene| {});
    /// ```
    pub fn multiplayer(mut self, options: Multiplayer) -> Self {
        self.0.multiplayer = Some(options);
        self
    }
}

impl Game {
    /// Register the options used when playing in a match.
    ///
    /// ```
    /// use thrum::{Game, Multiplayer, Scene};
    /// let _ = Game::new("Arena").scene(|_: &mut Scene| {})
    ///     .multiplayer(Multiplayer::players(1..=2));
    /// ```
    pub fn multiplayer(mut self, options: Multiplayer) -> Self {
        self.description.multiplayer = Some(options);
        self
    }

    pub(in crate::game) fn check_multiplayer(&self) -> Result {
        let Some(options) = &self.description.multiplayer else {
            return Ok(());
        };
        options.validate(&self.description.name, self.description.rate)
    }

    pub(in crate::game) fn require_multiplayer(&self) -> Result {
        if self.description.multiplayer.is_none() {
            return Err(Error::invalid(
                "match",
                "declare Multiplayer::players before starting a match",
            ));
        }
        self.check_multiplayer()
    }
}

/// Who may choose shared values and whether enough people are present.
/// The screen projects the last commit. Admission uses this tick's proposed
/// roster after all departures, arrivals and returns.
struct MatchControl {
    leader: Option<crate::Player>,
    here: usize,
    windowed_host: bool,
}

impl MatchControl {
    fn from_roster(roster: &crate::player::Roster, windowed_host: bool) -> Self {
        let mut here = 0;
        let mut leader = None;
        for occupant in roster
            .iter()
            .filter(|e| e.status == crate::PlayerStatus::Here)
        {
            here += 1;
            if leader.is_none() && (!windowed_host || occupant.player.seat() == 0) {
                leader = Some(occupant.player);
            }
        }
        Self {
            leader,
            here,
            windowed_host,
        }
    }

    fn leads(&self, player: crate::Player) -> bool {
        self.leader == Some(player)
    }

    fn check(&self, player: crate::Player, key: &str) -> Result {
        if self.leads(player) {
            return Ok(());
        }
        Err(Error::invalid(
            key,
            if self.windowed_host {
                "only the host may change shared settings in a match"
            } else {
                "only the lowest seat may change shared settings in a windowless match"
            },
        ))
    }
}

impl crate::TestGame {
    fn match_control(&self) -> MatchControl {
        MatchControl::from_roster(
            &self.session.world().state().players.roster,
            self.session.windowed_host(),
        )
    }

    pub(in crate::game) fn check_seated_setting(&self, key: &str) -> Result {
        self.match_control().check(self.my_player()?, key)
    }
}

impl crate::TestGame {
    pub(in crate::game) fn match_identity(&self) -> Result<thrum_core::sim::RuleSetIdentity> {
        self.definition
            .match_identity()
            .ok_or_else(|| Error::invalid("match", "multiplayer was not declared at startup"))
    }

    /// Read the local picture pose. The replica uses SESSION's controller
    /// endpoints for its own character and the committed endpoints otherwise.
    ///
    /// # Errors
    /// The entity has no transform of the requested dimension.
    ///
    /// ```
    /// fn pose(game: &thrum::TestGame, hero: thrum::Entity) -> thrum::Result<thrum::Pose3d> {
    ///     game.shown(hero)
    /// }
    /// ```
    pub fn shown<P: MatchPose>(&self, entity: crate::Entity) -> Result<P> {
        P::read(self, entity)
    }

    /// Return the local player, even while the seat has no character.
    ///
    /// # Errors
    /// The local match player has not entered or the host has no screen.
    ///
    /// ```
    /// fn mine(game: &thrum::TestGame) -> thrum::Result<thrum::Player> { game.my_player() }
    /// ```
    pub fn my_player(&self) -> Result<crate::Player> {
        let player = match self.session.match_screen() {
            None => {
                return Ok(self
                    .screens
                    .active()
                    .primary()
                    .player
                    .unwrap_or(crate::Player::FIRST));
            }
            Some(MatchScreen::Seated(player)) => player,
            Some(MatchScreen::NoWindow) => {
                return Err(Error::invalid(
                    "local player",
                    "the host has no local screen",
                ));
            }
            Some(MatchScreen::Loading) => {
                return Err(Error::invalid(
                    "local player",
                    "the peer is still loading the world",
                ));
            }
        };
        self.session
            .world()
            .state()
            .players
            .roster
            .get(player)
            .map(|entry| entry.player)
            .ok_or_else(|| {
                Error::invalid("local player", "the local seat is not present at this tick")
            })
    }

    /// Return the local player's current character. This needs the `multiplayer` feature; a game
    /// for one player asks for `character(Player::FIRST)`.
    ///
    /// # Errors
    /// The local player has not entered or has no character.
    ///
    /// ```
    /// fn mine(game: &thrum::TestGame) -> thrum::Result<thrum::Entity> { game.my_character() }
    /// ```
    pub fn my_character(&self) -> Result<crate::Entity> {
        self.character(self.my_player()?)
    }

    #[cfg(any(
        target_os = "macos",
        target_os = "linux",
        all(thrum_play, any(target_arch = "wasm32", target_os = "ios"))
    ))]
    pub(in crate::game) fn match_witness(&self) -> Option<serde_json::Value> {
        self.session.match_screen()?;
        let players = self.players();
        let roster = players.iter().map(|player| {
            let hero = players.character(player);
            let pose = hero.and_then(|hero| self.committed().stands::<crate::Transform2d>(hero));
            serde_json::json!({"seat": player.index(), "player": format!("{player:?}"),
                "status": format!("{:?}", players.status(player)), "hero": hero.map(|hero| format!("{hero:?}")),
                "position": pose.map(|pose| [pose.position.x.float(), pose.position.y.float()])})
        }).collect::<Vec<_>>();
        Some(serde_json::json!({
            "commit_tick": self.committed_tick(), "digest": format!("{:016x}", self.digest()),
            "scene_type": self.session.world().authority().state.stage.scene_value.as_ref().map(|value| value.0.label()),
            "local_seat": self.my_player().ok().map(crate::Player::index),
            "roster": roster,
        }))
    }

    // Listen hosts and replicas admit the same sampled frame types that a
    // solo world receives. In particular a held frame is not a new sample.
    #[expect(
        clippy::too_many_lines,
        reason = "barrier admission and dev-reply dispatch"
    )]
    fn commit_session_input(
        &mut self,
        frames: &[thrum_core::sim::InputFrame<crate::input::frame::session::Sample>;
             thrum_network::session::SLOTS],
        events: thrum_network::session::RosterEvents,
    ) -> Result {
        use crate::player::RosterChange;
        let windowed_host = self.session.windowed_host();
        let mut input = crate::run::input::TickInputs::from_frames(Box::new(
            frames
                .each_ref()
                .map(|frame| crate::input::frame::session::admitted(frame.axes, &frame.actions)),
        ));
        let has_profiles = !self.definition.program().profiles.is_empty();
        if has_profiles {
            input.profile.left = events.left;
        }
        for seat in 0..thrum_network::session::SLOTS {
            let bit = 1 << seat;
            let occupant = self.session.world().state().players.roster.occupant(seat);
            if let Some(occupant) = occupant {
                let player = occupant.player;
                if events.left & bit != 0 {
                    input.roster.push(RosterChange::Leave(player));
                } else if events.away & bit != 0 {
                    input.roster.push(RosterChange::Away(player));
                } else if events.back & bit != 0 {
                    input.roster.push(RosterChange::Back(player));
                }
            }
            if events.joined & bit != 0
                && (occupant.is_none_or(|entry| entry.status == crate::PlayerStatus::Bot)
                    || events.left & bit != 0)
            {
                if has_profiles {
                    input.profile.begin |= bit;
                } else {
                    input.roster.push(RosterChange::Join { seat, bot: false });
                }
            }
        }
        if has_profiles {
            for (seat, frame) in frames.iter().enumerate() {
                input.profile.pieces.extend(
                    frame
                        .actions
                        .iter()
                        .filter_map(|action| action.admitted_profile(seat)),
                );
            }
        }
        #[cfg(feature = "dev")]
        let mut setting_replies: Vec<(u64, Result)> = Vec::new();
        #[cfg(feature = "dev")]
        let mut edit_replies: Vec<(u64, Result)> = Vec::new();
        let mut local_setups = 0;
        if frames
            .iter()
            .flat_map(|frame| &frame.actions)
            .any(crate::input::frame::session::Sample::is_ordered)
        {
            // Associate actions with the stay at this commit's barrier,
            // including a person replacing a bot in the same commit.
            let mut roster = self.session.world().state().players.roster.clone();
            for change in &input.roster {
                change.preview(&mut roster);
            }
            let control = MatchControl::from_roster(&roster, windowed_host);
            let pausing = self
                .definition
                .multiplayer()
                .map_or(Pausing::Nobody, |options| options.pausing);
            let local_seat = self.my_player().ok().map(crate::Player::seat);
            for (seat, frame) in frames.iter().enumerate() {
                let Some(entry) = roster.occupant(seat) else {
                    continue;
                };
                if entry.status != crate::PlayerStatus::Here {
                    continue;
                }
                for action in &frame.actions {
                    if let Some(ask) = action.admitted_pause() {
                        let may_pause = pausing == Pausing::Anyone
                            || (pausing == Pausing::Host && windowed_host && seat == 0);
                        // Each request says its sender's own part, and is applied to
                        // the record as it stands, in the order admitted.
                        if may_pause {
                            input.pause.push(crate::runtime::PauseRequest {
                                player: entry.player,
                                ask,
                            });
                        }
                    } else if let Some(ready) = action.admits_ready() {
                        self.admit_ready(ready, entry.player, &mut input);
                    } else if let Some(setup) = action.admitted_setup() {
                        if self.controls_lobby(entry.player, &control) {
                            input.settings.push(Arc::clone(setup));
                        }
                        if local_seat == Some(seat) {
                            local_setups += 1;
                        }
                    } else if let Some(resume) = action.lobby_entry() {
                        if input.scene.is_none()
                            && (!resume
                                || self
                                    .session
                                    .world()
                                    .state()
                                    .resources
                                    .get::<lobby::LobbyCheckpoint>()
                                    .is_some_and(lobby::LobbyCheckpoint::held))
                        {
                            input.scene = self.lobby_destination(entry.player, &input, &control);
                            input.lobby_continue = resume && input.scene.is_some();
                        }
                    } else if action.is_restore() {
                        if windowed_host && seat == 0 {
                            self.take_restore(&mut input, action);
                        }
                    } else if let Some((offer, card)) = action.admitted_reply() {
                        if let Some(reply) =
                            self.session
                                .world()
                                .state()
                                .offers
                                .reply_at(entry.player, offer, card)
                        {
                            input.replies.push(reply);
                        }
                    } else if windowed_host
                        && seat == 0
                        && input.scene.is_none()
                        && let Some(scene) = action.admitted_scene_request(
                            self.definition
                                .program()
                                .names()
                                .0
                                .iter()
                                .map(|entry| entry.portable),
                            self.definition.program().content.as_ref(),
                        )
                    {
                        input.scene = Some(scene);
                    } else if let Some(setting) = action.admitted_shared_setting() {
                        if control.leads(entry.player) {
                            input.settings.push(Arc::clone(setting));
                        }
                        if local_seat == Some(seat) {
                            let ticket = self.session.network_mut().match_settings.answer();
                            #[cfg(not(feature = "dev"))]
                            debug_assert!(ticket.is_none());
                            #[cfg(feature = "dev")]
                            if let Some(id) = ticket {
                                let outcome = control.check(entry.player, "set_setting");
                                setting_replies.push((id, outcome));
                            }
                        }
                    } else if let Some(command) = action.admitted_command(
                        entry.player,
                        &self.definition.program().command_readers,
                    )? {
                        input.commands.push(command);
                    }
                    #[cfg(feature = "dev")]
                    if let Some(edit) = action.admitted_dev_edit() {
                        let reply_id = if local_seat == Some(seat) {
                            self.session.network_mut().edits.answer()
                        } else {
                            None
                        };
                        let outcome = if !windowed_host {
                            Err(Error::invalid(
                                "dev edit",
                                "a windowless match does not accept dev edits",
                            ))
                        } else if seat != 0 {
                            Err(Error::invalid(
                                "dev edit",
                                "only the host may send dev edits in a match",
                            ))
                        } else {
                            self.prepare_recorded_edit(&edit).map(|world_edit| {
                                input.edit = Some(world_edit);
                                if self.session.record().recording.is_some() {
                                    input.recorded_edit = Some(edit);
                                }
                            })
                        };
                        if let Some(id) = reply_id {
                            edit_replies.push((id, outcome));
                        }
                    }
                }
            }
        }
        let mut recorded = self.record_match_input(&input);
        if let Err(error) = self.step_admitted(&input) {
            let Some(piece) = input.restore.take() else {
                if recorded.is_some() {
                    self.write_admission(None);
                }
                #[cfg(feature = "dev")]
                self.fail_match_dev_replies(setting_replies, edit_replies, &error);
                return Err(error);
            };
            self.session
                .saves_mut()
                .storage
                .fail(&piece.slot, error.to_string());
            self.session.saves_mut().cancel();
            input.scene = None;
            input.cancel_restore = true;
            recorded = self.record_match_input(&input);
            if let Err(error) = self.step_admitted(&input) {
                if recorded.is_some() {
                    self.write_admission(None);
                }
                #[cfg(feature = "dev")]
                self.fail_match_dev_replies(setting_replies, edit_replies, &error);
                return Err(error);
            }
        }
        if let Some(recorded) = recorded {
            self.record_commit(recorded);
        }
        if local_setups > 0 {
            self.confirm_lobby_setup(local_setups);
        }
        #[cfg(feature = "dev")]
        self.send_match_dev_replies(setting_replies, edit_replies);
        Ok(())
    }
    /// A recorder cannot veto a confirmation that has already gone to peers.
    fn record_match_input(
        &mut self,
        input: &crate::run::input::TickInputs,
    ) -> Option<crate::game::recording::Input> {
        self.session.record().recording.as_ref()?;
        match crate::game::recording::Input::capture(input) {
            Ok(recorded) => {
                self.write_admission(Some(&recorded));
                Some(recorded)
            }
            Err(error) => {
                self.session.record_mut().recording = None;
                #[cfg(any(
                    all(thrum_play, target_os = "macos"),
                    all(feature = "dev", not(target_arch = "wasm32"))
                ))]
                self.session.record_mut().recorded_file.take();
                self.session.services_mut().restart_warning = Some(error.to_string());
                None
            }
        }
    }
}

impl crate::TestGame {
    /// The host admits at most one part in this tick. A destination can only
    /// follow the last part of the transfer in that same tick.
    fn take_restore(
        &self,
        input: &mut crate::run::input::TickInputs,
        action: &crate::input::frame::session::Sample,
    ) {
        let program = self.definition.program();
        if input.restore.is_none() {
            input.restore = action.admitted_restore_piece(
                program
                    .save_decoders
                    .iter()
                    .map(|decoder| (decoder.name, decoder.max)),
            );
        }
        if input.scene.is_none()
            && input
                .restore
                .as_ref()
                .is_some_and(|piece| piece.offset + piece.bytes.len() == piece.total)
        {
            input.scene = action.admitted_restore_scene(
                program.names().0.iter().map(|entry| entry.portable),
                program.content.as_ref(),
            );
        }
    }
}

#[cfg(test)]
pub(in crate::game) mod tests {
    pub(in crate::game) mod baseline;
    mod build_identity;
    mod catalog_identity;
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    mod dev_authority;
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    mod dev_network;
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    mod dev_reads;
    mod listen;
    mod live;
    mod pause;
    mod saves;
    pub(in crate::game) mod seats;
    // platform-only tests: only the Mac hosts from a window
    #[cfg(all(thrum_play, target_os = "macos"))]
    mod together;
    use crate::prelude::*;

    pub(in crate::game) fn fixture_game(game: Game) -> Game {
        if game.description.rules_module.is_some() {
            return game;
        }
        game.add(crate::RulesModule::declared(
            module_path!(),
            "crate::game::host::matches",
            None,
            None,
            (None, None, "thrum-game", None),
        ))
    }

    fn headless(
        game: Game,
        identity: thrum_core::sim::RuleSetIdentity,
        seed: u64,
        limit: usize,
    ) -> Result<super::world::MatchWorld> {
        game.check_multiplayer()?;
        let value = (game.first)();
        let game = game.start_with_entry(
            value,
            seed,
            crate::game::DEFAULT_HISTORY,
            &crate::game::restart::Entry::Match {
                headless: true,
                startup_slot: true,
            },
        )?;
        Ok(super::world::MatchWorld::new(
            game,
            identity,
            limit,
            super::world::Role::Headless,
        ))
    }

    fn client(
        world: super::world::MatchWorld,
        link: thrum_transport::Link,
        now: u64,
    ) -> thrum_network::session::Client<super::world::MatchWorld, crate::input::frame::session::Wire>
    {
        let wire = world.wire();
        thrum_network::session::Client::adaptive(world, wire, link, now)
    }

    #[derive(Event)]
    struct Dust;

    #[derive(Resource)]
    struct Speed(u32);

    fn stands() -> impl Spawn {
        (Transform2d::ORIGIN,)
    }

    fn reads_crowd(_: Query<'_, &Transform2d>) {}

    fn moves_using_confirmed_reads(
        _: &mut Transform2d,
        _: Level2d<'_>,
        _: Res<'_, Speed>,
        _: Tick,
        _: Emit<'_, Dust>,
    ) {
    }

    fn reads_events(_: Events<'_, Dust>) {}

    #[test]
    fn a_match_takes_any_control_line_and_runs_alone_what_needs_only_its_character() {
        fn alone(control: impl Fn(&mut Scene) + Send + Sync + 'static) -> bool {
            let game = Game::new("Arena")
                .multiplayer(Multiplayer::players(1..=4))
                .resource(Speed(4))
                .scene(move |scene: &mut Scene| {
                    scene.players().spawn(stands);
                    control(scene);
                })
                .test()
                .unwrap();
            game.definition.program().controller_rules().enabled()
        }
        assert!(alone(|scene| {
            scene.players().control(moves_using_confirmed_reads);
        }));
        // What the crowd or another rule has a say in needs the whole world.
        assert!(!alone(|scene| {
            scene.players().control(reads_crowd);
        }));
        assert!(!alone(|scene| {
            scene.players().control(reads_events);
        }));
        assert!(!alone(|scene| {
            scene
                .players()
                .control(moves_using_confirmed_reads)
                .unpredicted();
        }));
    }

    #[test]
    fn a_grace_no_match_can_keep_is_refused_by_the_check() {
        let game = |grace| {
            Game::new("Arena")
                .multiplayer(Multiplayer::players(1..=4).grace(grace))
                .scene(|_: &mut Scene| {})
        };
        // 65,535 ticks at the default 60 a second.
        game(seconds(1_092)).check_multiplayer().unwrap();
        let error = game(seconds(1_093)).check_multiplayer().unwrap_err();
        assert!(error.to_string().contains("grace"), "{error}");
    }

    #[test]
    fn invalid_match_seat_ranges_are_refused() {
        for range in [0..=2, 1..=17, RangeInclusive::new(4, 2)] {
            let game = Game::new("Arena")
                .multiplayer(Multiplayer::players(range))
                .scene(|_: &mut Scene| {});
            let error = game.check_multiplayer().unwrap_err().to_string();
            assert!(error.contains("1..=16"), "{error}");
        }
    }

    use std::ops::RangeInclusive;
}
