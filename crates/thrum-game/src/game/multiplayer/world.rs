use crate::game::SessionMode;
use thrum_core::{
    WorldEpoch,
    profile::{StateBytes, StateDecodeError},
    sim::{GameRuntime, InputFrame, RuleSetIdentity, RuntimeHistory},
};
use thrum_network::session::{Host, RosterEvents, SLOTS, Settings, World};

use super::Result;
use crate::{
    Error, TestGame,
    input::frame::session::{Sample, Wire},
    player::TickInputs,
    runtime::{Authority, Candidate, State},
    save::params::ScreenSaveRole,
};

struct Baseline<'a> {
    identity: RuleSetIdentity,
    expected: u64,
    bytes: &'a [u8],
    limit: usize,
}

impl Baseline<'_> {
    fn decode(
        self,
        runtime: &mut GameRuntime<Authority>,
        authority: &Authority,
        capacity: usize,
    ) -> Result<State> {
        let state = runtime
            .restore_world_image_with(self.identity, self.bytes, self.limit, |tick, reader| {
                if tick != self.expected {
                    return Err(StateDecodeError::Invalid);
                }
                State::read_image(
                    reader,
                    &authority.program,
                    &authority.state,
                    tick,
                    capacity,
                    None,
                )
            })
            .map_err(|why| Error::invalid("match baseline", why.to_string()))?;
        let world = runtime.read();
        let bad_entity = (0..u32::try_from(capacity)
            .map_err(|_| Error::invalid("match baseline", "invalid world capacity"))?)
            .filter_map(|slot| world.live_at_slot(slot))
            .any(|slot| slot.stable_id().0 == 0 || slot.stable_id().0 > state.next_entity);
        if bad_entity {
            return Err(Error::invalid(
                "match baseline",
                "an entity exceeds the image identity counter",
            ));
        }
        for entry in state.roster.iter() {
            if entry
                .character
                .is_some_and(|entity| runtime.handle(entity.stable()).is_none())
            {
                return Err(Error::invalid(
                    "match baseline",
                    "roster character is not in the world",
                ));
            }
        }
        for entity in state
            .tree
            .attached_entities()
            .chain(state.tree.hidden_entities())
        {
            if runtime.handle(entity.stable()).is_none()
                || state
                    .tree
                    .parent(entity)
                    .is_some_and(|parent| runtime.handle(parent.stable()).is_none())
            {
                return Err(Error::invalid(
                    "match baseline",
                    "an entity family references a missing entity",
                ));
            }
        }
        Ok(state)
    }
}

pub(super) struct MatchWorld {
    pub(super) game: TestGame,
    pub(super) identity: RuleSetIdentity,
    pub(super) limit: usize,
    pub(super) controller_rules: Option<std::sync::Arc<crate::scene::ControllerRules>>,
    pub(super) local_stay: Option<crate::Player>,
    profile_send: Option<ProfileSend>,
    pub(super) guesses: super::ahead::Guesses,
}

/// This machine's profiles on their way to the host.
struct ProfileSend {
    bytes: Vec<u8>,
    /// The next byte to send. `None` until it is read from the world, where the host says what has arrived.
    /// A piece the host already has does no harm; a gap would never fill.
    next: Option<usize>,
}

#[derive(Clone, Copy)]
pub(super) enum Role {
    Listen,
    Headless,
    Replica { windowed_host: bool },
}

impl Role {
    const fn screen_saves(self) -> ScreenSaveRole {
        match self {
            Self::Listen => ScreenSaveRole::Local,
            Self::Replica {
                windowed_host: true,
            } => ScreenSaveRole::Guest,
            Self::Headless
            | Self::Replica {
                windowed_host: false,
            } => ScreenSaveRole::WindowlessMatch,
        }
    }

    const fn is_authority(self) -> bool {
        !matches!(self, Self::Replica { .. })
    }
}

impl MatchWorld {
    pub(super) fn epoch(&self) -> WorldEpoch {
        self.game.session.world.runtime.epoch()
    }

    /// The bounds of a match of this game, at its tick rate.
    pub(super) fn settings(&self) -> Result<Settings> {
        self.game
            .definition
            .multiplayer
            .as_ref()
            .ok_or_else(|| {
                Error::invalid("match host", "declare Multiplayer::players before hosting")
            })?
            .settings(self.game.definition.program.rate())
    }

    pub(super) fn host(
        self,
        mut settings: Settings,
        id: [u8; 16],
        now: u64,
    ) -> Result<Host<Self, Wire>> {
        let SessionMode::MatchHost { listen } = self.game.session.mode else {
            return Err(Error::invalid(
                "match host",
                "a replica cannot host a match",
            ));
        };
        let own = self.settings()?;
        let player_limit = self
            .game
            .definition
            .multiplayer
            .as_ref()
            .map_or(1, super::Multiplayer::seat_limit);
        settings.tick_us = own.tick_us;
        settings.grace = own.grace;
        let seed = self.game.session.world.authority.state.seed;
        let wire = self.wire();
        Host::with_player_limit(self, wire, settings, id, seed, listen, now, player_limit)
            .map_err(|why| Error::invalid("match host", why.to_string()))
    }

    pub(super) fn wire(&self) -> Wire {
        Wire::registered(
            &self.game.definition.program,
            &self.game.definition.shared_settings,
        )
    }

    pub(super) fn new(game: TestGame, identity: RuleSetIdentity, limit: usize, role: Role) -> Self {
        let controller_rules = matches!(role, Role::Replica { .. })
            .then(|| game.definition.program.controller_rules());
        let waits = controller_rules
            .as_ref()
            .and_then(|rules| rules.waits().cloned());
        let controller_rules = controller_rules
            .filter(crate::scene::ControllerRules::enabled)
            .map(std::sync::Arc::new);
        let mut world = Self {
            game,
            controller_rules,
            identity,
            limit,
            local_stay: matches!(role, Role::Listen).then_some(crate::Player::FIRST),
            profile_send: None,
            guesses: super::ahead::Guesses::default(),
        };
        world.game.session.mode = match role {
            Role::Listen | Role::Headless => SessionMode::MatchHost {
                listen: matches!(role, Role::Listen),
            },
            Role::Replica { windowed_host } => SessionMode::MatchGuest { windowed_host },
        };
        world.guesses.waits = waits;
        world.game.session.match_screen = Some(match role {
            Role::Listen => super::MatchScreen::Seated(0),
            Role::Headless => super::MatchScreen::NoWindow,
            Role::Replica { .. } => super::MatchScreen::Loading,
        });
        world.game.presentation.screen.session.state = match role {
            Role::Listen => super::SessionState::Hosting {
                ticket: None,
                invite: None,
                players: world.game.players().count(),
            },
            Role::Headless => super::SessionState::Playing,
            Role::Replica { .. } => super::SessionState::Joining {
                progress: "Contacting the host",
            },
        };
        world.game.presentation.screen.match_saves.role = role.screen_saves();
        if !role.is_authority() {
            world.game.session.world.candidate.newborns =
                Some(super::prediction::births::Newborns::default());
        }
        if world.controller_rules.is_some() {
            world.game.session.world.candidate.control_emissions = Some(Vec::new());
            world.game.presentation.screen.predicted_events.early = true;
        }
        #[cfg(feature = "dev")]
        {
            world.game.session.dev_access = match role {
                Role::Listen => crate::game::dev::Access::MatchListenHost,
                Role::Headless => crate::game::dev::Access::MatchHeadlessHost,
                Role::Replica { windowed_host } => {
                    crate::game::dev::Access::MatchGuest { windowed_host }
                }
            };
        }
        world
    }

    pub(super) fn profile_piece(&mut self, seat: usize) -> Option<Sample> {
        use crate::game::save::profile::{CHUNK, Intake, packed};
        let progress = self
            .game
            .session
            .world
            .authority
            .state
            .resources
            .get::<Intake>()?
            .offset(seat)?;
        let ProfileSend { bytes, next } = self.profile_send.get_or_insert_with(|| ProfileSend {
            bytes: packed(
                &self.game.definition.program.profiles,
                &self.game.session.saves.storage,
            ),
            next: None,
        });
        let offset = *next.get_or_insert(progress);
        if offset >= bytes.len() {
            return None;
        }
        let end = offset.saturating_add(CHUNK).min(bytes.len());
        Some(Sample::profile_piece(
            u32::try_from(bytes.len()).ok()?,
            u32::try_from(offset).ok()?,
            &bytes[offset..end],
        ))
    }

    pub(super) fn sent_profile_piece(&mut self) {
        if let Some(ProfileSend {
            bytes,
            next: Some(next),
        }) = &mut self.profile_send
        {
            *next = next
                .saturating_add(crate::game::save::profile::CHUNK)
                .min(bytes.len());
        }
    }

    /// Start over on a new link. What was sent on the old one may not have arrived, and the host may have given
    /// the seat up and take this machine in as a new player.
    #[cfg(thrum_play)]
    pub(super) fn relink(&mut self) {
        self.game.lobby_asks_again();
        self.local_stay = None;
        self.resend_profile();
    }

    fn resend_profile(&mut self) {
        if let Some(send) = &mut self.profile_send {
            send.next = None;
        }
    }

    pub(super) fn bind_local(&mut self, slot: Option<usize>) -> Option<crate::Player> {
        let player = slot
            .and_then(|seat| {
                self.game
                    .session
                    .world
                    .authority
                    .state
                    .roster
                    .occupant(seat)
            })
            .filter(|entry| entry.status != crate::PlayerStatus::Bot)
            .map(|entry| entry.player);
        if self.local_stay.is_none() && player.is_some() {
            self.local_stay = player;
            self.profile_send = None;
            // A world played ahead has things in it that may not come to be. Its next confirmed tick is soon.
            if !self.game.presentation.screen.prediction.whole.on() {
                self.confirm_owned_saves();
            }
        }
        player.filter(|player| Some(*player) == self.local_stay)
    }

    pub(super) const fn is_authority(&self) -> bool {
        matches!(self.game.session.mode, SessionMode::MatchHost { .. })
    }

    fn confirm_owned_saves(&mut self) {
        self.game.session.saves.storage.confirmed_match(
            &self.game.session.world.authority.state,
            self.game.session.world.runtime.tick(),
            self.game.session.world.history.oldest_tick(),
            self.is_authority(),
            self.local_stay,
        );
        self.game.report_notices();
    }
}

impl TestGame {
    fn reset_match_screen(&mut self, baseline_tick: u64) {
        if let Some(events) = &mut self.presentation.frames_events {
            *events = crate::frame::events::EventRing::default();
            let baseline = events.counts_through(None);
            for callback in self.definition.frames.iter().flatten() {
                callback.rewind(
                    &mut self.presentation.screen,
                    baseline_tick,
                    &baseline,
                    true,
                );
            }
        }
        self.presentation.shown_scene = None;
        self.session.input_scene = None;
        self.session.inputs = TickInputs::default();
        self.session.saves.restore = None;
        self.session.pending_commands.clear();
        self.presentation.screen.outbox.get_mut().clear();
        self.presentation.screen.replies.get_mut().clear();
        self.presentation.screen.requested_pause.take();
        // A hold asked for and lost with the inputs is asked for again at once.
        self.presentation.screen.interface.get_mut().asked_hold = None;
        self.presentation.screen.requested_restore.get_mut().take();
        self.presentation.screen.last_page = None;
        self.presentation.screen.reset_pose_cuts();
        self.presentation.screen.prediction = super::prediction::Presentation::default();
        self.presentation.screen.predicted_events.reset();
        self.presentation.passed = None;
        self.session
            .sampler
            .resume(&self.session.world.authority.state.input);
        self.sync_input_state();
    }
}

impl World for MatchWorld {
    type Action = Sample;
    type Error = Error;

    fn tick(&self) -> u64 {
        self.game.committed_tick()
    }

    fn identity(&self) -> RuleSetIdentity {
        self.identity
    }

    fn step(&mut self, frames: &[InputFrame<Sample>; SLOTS], events: RosterEvents) -> Result {
        self.timed(|world| world.commit(frames, events))?;
        if self.guesses.endpoints.is_some() {
            self.guesses
                .retain(self.game.committed_tick(), self.game.digest());
        }
        Ok(())
    }

    fn step_cost(&self) -> Option<f64> {
        self.can_go_back().then(|| self.guesses.cost.micros())
    }

    fn goes_on(action: &Sample) -> bool {
        action.is_a_hand()
    }

    fn guess(&mut self, frames: &[InputFrame<Sample>; SLOTS]) -> Result {
        self.guess_with_digest(frames, false)
    }

    fn guess_with_digest(&mut self, frames: &[InputFrame<Sample>; SLOTS], due: bool) -> Result {
        self.timed(|world| world.guess_once(frames, due))
    }

    fn guessed_digest(&self, tick: u64) -> Option<u64> {
        self.game.session.unconfirmed.digest(tick)
    }

    fn take_back(&mut self, ticks: u64) -> Result {
        self.go_back(ticks)
    }

    fn keep(&mut self, tick: u64) -> bool {
        self.keep_guess(tick)
    }

    fn digest(&self) -> u64 {
        self.game.digest()
    }

    fn digest_with_parts(
        &self,
        partial: &mut dyn FnMut(thrum_network::session::DigestPart),
    ) -> u64 {
        self.game
            .session
            .world
            .runtime
            .world_digest(
                &self.game.session.world.authority.state,
                |schema, digest| {
                    partial((schema.0, digest));
                },
            )
            .expect("the SDK only registers portable columns")
    }

    fn image(&self, destination: &mut StateBytes) -> Result {
        self.game
            .session
            .world
            .runtime
            .write_world_image_with(self.identity, destination, |sink| {
                self.game.session.world.authority.state.write_image(sink);
            })
            .map_err(|why| Error::invalid("match baseline", why.to_string()))
    }

    fn restore(&mut self, tick: u64, image: &[u8]) -> Result {
        self.install_image(tick, image, |_, _| {})?;
        self.resend_profile();
        self.confirm_owned_saves();
        Ok(())
    }
}

impl MatchWorld {
    /// Commit a tick of the match.
    fn commit(&mut self, frames: &[InputFrame<Sample>; SLOTS], events: RosterEvents) -> Result {
        #[cfg(feature = "dev")]
        self.game.__dev_pump();
        let windowed = matches!(
            self.game.session.mode,
            SessionMode::MatchHost { listen: true }
                | SessionMode::MatchGuest {
                    windowed_host: true
                }
        );
        self.game.commit_session_input(frames, events, windowed)?;
        if self.is_authority() {
            let saves = std::mem::take(&mut self.game.session.world.candidate.save_requests);
            self.game.save_committed_requests(saves);
        }
        self.confirm_owned_saves();
        #[cfg(feature = "dev")]
        self.game.publish_dev_tick();
        Ok(())
    }

    /// Leave the match for the solo world kept from before it, with the progress this player has made since.
    #[cfg(thrum_play)]
    pub(super) fn go_home(mut self, tick: u64, image: &[u8]) -> Result<TestGame> {
        self.install_image(tick, image, crate::game::save::Storage::bring_progress)?;
        self.game.session.mode = SessionMode::Solo;
        Ok(self.game)
    }

    fn install_image(
        &mut self,
        tick: u64,
        image: &[u8],
        adjust: impl FnOnce(&mut crate::game::save::Storage, &mut State),
    ) -> Result {
        let epoch = WorldEpoch(
            self.epoch()
                .0
                .checked_add(1)
                .ok_or_else(|| Error::invalid("match baseline", "world epochs exhausted"))?,
        );
        let game = &mut self.game;
        let capacity = game.session.world.runtime.read().capacity();
        let (mut registry, systems) = game.definition.program.match_runtime_parts()?;
        if game.session.world.authority.state.presentation {
            crate::game::register_picture_columns(
                &mut registry,
                game.definition
                    .frames
                    .iter()
                    .flatten()
                    .flat_map(|callback| callback.columns.iter().copied()),
                game.is_3d(),
            )?;
        }
        let mut runtime =
            GameRuntime::new_published_with_rule_boundaries(epoch, capacity, registry, systems)
                .map_err(|why| Error::invalid("match baseline", why.to_string()))?;
        runtime.set_crew_policy(game.session.world.runtime.crew_policy());
        let mut state = Baseline {
            identity: self.identity,
            expected: tick,
            bytes: image,
            limit: self.limit,
        }
        .decode(&mut runtime, &game.session.world.authority, capacity)?;

        // Change no live state until the fresh runtime and every reference
        // into it have been validated. Keep the existing compiled game,
        // local screen values, settings backend, slots and dev connection.
        adjust(&mut game.session.saves.storage, &mut state);
        game.session.world.authority.bound = game.definition.program.bind(&runtime);
        game.session.world.authority.state = state;
        game.session.unconfirmed.clear();
        game.session.inbox.clear();
        game.session.world.authority.inputs = TickInputs::default();
        game.session.world.candidate = Candidate {
            notes: thrum_core::noted::Notes::default(),
            control_emissions: game.session.world.candidate.control_emissions.take(),
            newborns: game.session.world.candidate.newborns.take(),
            seat_limit: game.session.world.candidate.seat_limit,
            ..Candidate::for_program(&game.definition.program, capacity)
        };
        runtime.publish_initial(
            &mut game.session.world.authority,
            &mut game.session.world.candidate,
        );
        game.session.world.history = RuntimeHistory::new(
            &runtime,
            &game.session.world.authority,
            game.session.world.history_ticks,
        );
        game.session.world.runtime = runtime;
        game.reset_match_screen(tick);
        Ok(())
    }
}
