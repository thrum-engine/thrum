//! Admission, recording and output for a run. A rules trip borrows the world
//! and the output buffers together and returns them before the next admission.

use std::any::TypeId;
#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
use std::collections::HashMap;

#[cfg(feature = "multiplayer")]
pub(super) mod settings;

#[cfg(all(feature = "dev", feature = "multiplayer"))]
mod edits;

pub(super) mod handoff;
pub(super) mod idle;
pub(super) mod options;

pub(super) enum SessionMode {
    Solo,
    Replay(ReplayState),
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    Trial(EventCounterTap),
    #[cfg(feature = "multiplayer")]
    MatchHost {
        listen: bool,
    },
    #[cfg(feature = "multiplayer")]
    MatchGuest {
        windowed_host: bool,
        stay: GuestStay,
    },
}

/// A link may recover the same player after a repair. Losing sight of a
/// player does not entitle us to the next occupant of that seat.
#[cfg(feature = "multiplayer")]
pub(super) enum GuestStay {
    Unbound,
    Seated(crate::Player),
    Waiting(crate::Player),
}

#[cfg(feature = "multiplayer")]
impl GuestStay {
    const fn player(&self) -> Option<crate::Player> {
        match *self {
            Self::Unbound => None,
            Self::Seated(player) | Self::Waiting(player) => Some(player),
        }
    }
}

/// Only a fresh recording can replace a failed cursor. A failure may
/// follow a successful commit, so retrying the same input is unsafe.
pub(super) enum ReplayState {
    Reading(Box<recording::Playback>),
    Refused(Box<str>),
    /// The clock is held after the last tick or while a trace owns the cursor.
    Stopped,
}

impl SessionMode {
    /// Count fresh emissions as they leave the world, before any inbox is
    /// drained. A trial with nobody to read payloads never owns their bytes.
    pub(super) fn deliver(&mut self, fresh: impl Iterator<Item = (TypeId, usize)>) -> bool {
        #[cfg(any(not(feature = "dev"), target_arch = "wasm32"))]
        drop(fresh);
        match self {
            Self::Solo | Self::Replay(_) => true,
            #[cfg(feature = "multiplayer")]
            Self::MatchHost { .. } | Self::MatchGuest { .. } => true,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            Self::Trial(tap) => {
                for (kind, count) in fresh {
                    if let Some(total) = tap.counts.get_mut(&kind) {
                        *total += count as u64;
                    }
                }
                tap.reads_inbox
            }
        }
    }

    pub(super) fn has_viewer(&self) -> bool {
        match self {
            Self::Solo | Self::Replay(_) => true,
            #[cfg(feature = "multiplayer")]
            Self::MatchHost { .. } | Self::MatchGuest { .. } => true,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            Self::Trial(tap) => tap.viewer,
        }
    }

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn trial(
        kinds: impl Iterator<Item = TypeId>,
        reads_inbox: bool,
        viewer: bool,
    ) -> Self {
        Self::Trial(EventCounterTap {
            counts: kinds.map(|kind| (kind, 0)).collect(),
            reads_inbox,
            viewer,
        })
    }

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn count(&self, kind: TypeId) -> u64 {
        let Self::Trial(tap) = self else {
            unreachable!("only a trial has event measures")
        };
        tap.counts[&kind]
    }
}

#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
pub(super) struct EventCounterTap {
    counts: HashMap<TypeId, u64>,
    reads_inbox: bool,
    viewer: bool,
}

/// Speculation carries evidence of what was emitted. It has no facility
/// for storing a checkpoint or running its lazy capture.
#[cfg(feature = "multiplayer")]
struct Guess<E> {
    endpoint: thrum_core::sim::RuntimeEndpoint,
    digest: Option<u64>,
    emissions: E,
}

#[cfg(feature = "multiplayer")]
#[derive(Default)]
pub(super) struct UnconfirmedGuessRing<E>(std::collections::VecDeque<Guess<E>>);

#[cfg(feature = "multiplayer")]
impl<E> UnconfirmedGuessRing<E> {
    /// The first guess follows the last confirmation on the same branch.
    pub(super) fn last_confirmed(&self) -> Option<u64> {
        self.0.front()?.endpoint.tick().checked_sub(1)
    }

    /// The roster and the progress for a new binding must come from the same
    /// confirmation, even when the first picture after restore is predicted.
    fn confirmed_state<'a>(
        &self,
        world: &'a WorldRun,
    ) -> Option<(&'a crate::runtime::AuthorityState, u64)> {
        if let Some(tick) = self.last_confirmed() {
            Some((world.state_at(tick)?, tick))
        } else {
            Some((world.state(), world.tick()))
        }
    }

    pub(super) fn full(&self) -> bool {
        self.0.len() >= 64
    }

    pub(super) fn remember(
        &mut self,
        endpoint: thrum_core::sim::RuntimeEndpoint,
        digest: Option<u64>,
        emissions: E,
    ) {
        assert!(!self.full());
        debug_assert!(
            self.0
                .back()
                .is_none_or(|last| last.endpoint.tick().checked_add(1) == Some(endpoint.tick()))
        );
        self.0.push_back(Guess {
            endpoint,
            digest,
            emissions,
        });
    }

    pub(super) fn digest(&self, tick: u64) -> Option<u64> {
        self.0
            .front()
            .filter(|first| first.endpoint.tick() == tick)?
            .digest
    }

    pub(super) fn confirm(&mut self, tick: u64) -> Option<(E, Option<u64>)> {
        let guess = self.0.pop_front_if(|first| first.endpoint.tick() == tick)?;
        Some((guess.emissions, guess.digest))
    }

    pub(super) fn clear(&mut self) {
        self.0.clear();
    }
}

#[cfg(feature = "dev")]
pub(super) mod held;
#[cfg(all(feature = "dev", feature = "multiplayer"))]
pub(super) mod network;
#[cfg(feature = "multiplayer")]
use super::multiplayer::{MatchScreen, SessionState, connection::MatchConnection};
mod controls;
use super::recording::state::RecordingState;
use super::save::SaveCoordinator;
#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
use crate::run::input::TickInputs;
use crate::runtime::{CommitPolicy, EventBuffers, TripOutputs};
use controls::InputQueue;
use {
    super::{input, recording, save, seat},
    crate::run::WorldRun,
};
/// A worker can run the admitted input and return the trip. Only this
/// module can assemble the world, input and outputs or separate them again.
#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
pub(super) struct Trip {
    borrower: seat::Borrower,
    world: Box<WorldRun>,
    input: Box<TickInputs>,
    policy: CommitPolicy,
    outputs: TripOutputs,
}

#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
impl Trip {
    pub(super) fn execute(&mut self) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
        let input = crate::run::input::AdmittedInput::check(&self.input)?;
        self.world
            .advance(input, true, self.policy, &mut self.outputs)
    }
}

#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
impl RunSession {
    pub(super) fn lend(
        &mut self,
        borrower: &seat::Borrower,
        mut input: Box<TickInputs>,
        digest: bool,
    ) -> Trip {
        let policy = self.local_policy(digest);
        input.as_mut().clone_from(&self.controls.inputs);
        Trip {
            borrower: borrower.clone(),
            world: self.world.lend(borrower),
            input,
            policy,
            outputs: std::mem::take(&mut self.outputs),
        }
    }

    pub(super) fn awaits(&self, lane: &seat::Borrower) -> bool {
        self.world.awaits(lane)
    }

    pub(super) fn receive(&mut self, trip: Trip) -> Box<TickInputs> {
        self.world.receive(&trip.borrower, trip.world);
        self.outputs = trip.outputs;
        trip.input
    }
}

/// Scene entry has committed. Neither the screen nor a live connection has been installed.
pub(super) struct Opening {
    pub(super) world: WorldRun,
    pub(super) storage: save::Storage,
    pub(super) mode: SessionMode,
    pub(super) sampler: input::Sampler,
    pub(super) inbox: EventBuffers,
    pub(super) initial_image: Option<handoff::ReloadImage>,
    pub(super) initial_entry: Option<recording::Start>,
    pub(super) reload_outcome: Option<handoff::ReloadOutcome>,
    pub(super) restart_warning: Option<String>,
}

/// Owns admission, rewind, persistence and the mode in which a world advances.
pub(super) struct RunSession {
    #[cfg(feature = "dev")]
    diagnostics: crate::fault::Diagnostics,
    /// Output failures belong to the run even when no picture is requested.
    warnings: Vec<String>,
    outputs: TripOutputs,
    mode: SessionMode,
    inbox: EventBuffers,
    world: seat::WorldSeat<WorldRun>,
    record: RecordingState,
    saves: SaveCoordinator,

    controls: InputQueue,
    services: SessionServices,
    #[cfg(feature = "multiplayer")]
    network: MatchState,
}

/// Storage bindings, launch settings and notices that live across a change of scene.
pub(super) struct SessionServices {
    pub(super) restart_warning: Option<String>,
    /// The scene entry whose standing 3D level this code's own was refused in place of, and the
    /// level the standing one was last brought up to.
    #[cfg(feature = "dev")]
    pub(super) level_behind: Option<(u64, Vec<u8>)>,
    /// What a tool held in the game before this one, until its link attaches here.
    #[cfg(feature = "dev")]
    pub(super) held_before: Vec<held::Held>,
    pub(super) reload_outcome: Option<handoff::ReloadOutcome>,
    pub(super) hosted: bool,
    pub(super) settings_storage: options::Storage,
    pub(super) bindings_store: options::Bindings,
    #[cfg(feature = "dev")]
    pub(super) dev_key: Option<crate::Key>,
    /// Suppress repeated diagnostics about the running world.
    pub(super) idle: idle::Idle,
}

/// The connection and the ordered requests still awaiting confirmation.
#[cfg(feature = "multiplayer")]
pub(super) struct MatchState {
    #[cfg(feature = "multiplayer")]
    pub(super) connection: MatchConnection,
    #[cfg(feature = "multiplayer")]
    pub(super) match_settings: settings::MatchSettings,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pub(super) edits: edits::MatchEdits,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pub(super) match_network: network::MatchNetworkState,
    #[cfg(feature = "multiplayer")]
    pub(super) unconfirmed: UnconfirmedGuessRing<EventBuffers>,
}
impl RunSession {
    pub(super) fn new(#[cfg(feature = "dev")] dev_key: Option<crate::Key>, entry: Opening) -> Self {
        let Opening {
            world,
            storage,
            mode,
            inbox,
            sampler,
            initial_image,
            initial_entry,
            reload_outcome,
            restart_warning,
        } = entry;
        Self {
            #[cfg(feature = "dev")]
            diagnostics: world.candidate().execution.diagnostics(),
            warnings: Vec::new(),
            outputs: TripOutputs::default(),
            mode,
            inbox,
            world: seat::WorldSeat::new(world),
            record: RecordingState::new(initial_entry, initial_image),
            saves: SaveCoordinator::new(storage),
            controls: InputQueue::new(sampler),
            services: SessionServices {
                restart_warning,
                #[cfg(feature = "dev")]
                level_behind: None,
                #[cfg(feature = "dev")]
                held_before: Vec::new(),
                reload_outcome,
                hosted: false,
                settings_storage: options::Storage::default(),
                bindings_store: options::Bindings::default(),
                #[cfg(feature = "dev")]
                dev_key,
                idle: idle::Idle::default(),
            },
            #[cfg(feature = "multiplayer")]
            network: MatchState {
                #[cfg(feature = "multiplayer")]
                connection: MatchConnection::default(),
                #[cfg(feature = "multiplayer")]
                match_settings: settings::MatchSettings::default(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                edits: edits::MatchEdits::default(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                match_network: network::MatchNetworkState::default(),
                #[cfg(feature = "multiplayer")]
                unconfirmed: UnconfirmedGuessRing::default(),
            },
        }
    }

    pub(super) fn first_publication(&mut self) -> crate::runtime::PublishedWorld {
        let world = self.world.attached();
        self.outputs.seal(
            world.authority(),
            world.runtime(),
            world.latest().expect("initial publication"),
        )
    }

    pub(super) fn world(&self) -> &WorldRun {
        self.world.attached()
    }
    pub(super) fn world_mut(&mut self) -> &mut WorldRun {
        self.world.attached_mut()
    }
    pub(super) fn local(&self) -> Option<&WorldRun> {
        self.world.present()
    }
    pub(super) fn record(&self) -> &RecordingState {
        &self.record
    }
    pub(super) const fn record_mut(&mut self) -> &mut RecordingState {
        &mut self.record
    }
    pub(super) fn saves(&self) -> &SaveCoordinator {
        &self.saves
    }
    pub(super) fn saves_mut(&mut self) -> &mut SaveCoordinator {
        &mut self.saves
    }
    pub(super) fn inbox(&mut self) -> &mut EventBuffers {
        &mut self.inbox
    }
    pub(super) fn outputs(&mut self) -> &mut TripOutputs {
        &mut self.outputs
    }
    pub(super) fn warnings(&mut self) -> &mut Vec<String> {
        &mut self.warnings
    }
    pub(super) fn deliver(&mut self, fresh: impl Iterator<Item = (TypeId, usize)>) -> bool {
        self.mode.deliver(fresh)
    }

    /// The tool reports the session that actually owns the next input.
    /// There is no separate role to set on reconnect or clear on return home.
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pub(super) const fn dev_access(&self) -> network::Access {
        use network::Access;
        match self.mode {
            SessionMode::Solo | SessionMode::Replay(_) => Access::Solo,
            #[cfg(not(target_arch = "wasm32"))]
            SessionMode::Trial(_) => Access::Solo,
            SessionMode::MatchHost { listen: true } => Access::MatchListenHost,
            SessionMode::MatchHost { listen: false } => Access::MatchHeadlessHost,
            SessionMode::MatchGuest { windowed_host, .. } => Access::MatchGuest { windowed_host },
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn host_match(&mut self, listen: bool) {
        self.mode = SessionMode::MatchHost { listen };
        let state = if listen {
            SessionState::Hosting {
                ticket: None,
                invite: None,
                players: crate::Players(&self.world().state().players.roster).count(),
            }
        } else {
            SessionState::Playing
        };
        self.network.connection.connected(state);
    }

    #[cfg(feature = "multiplayer")]
    pub(super) const fn hosts_match(&self) -> bool {
        matches!(self.mode, SessionMode::MatchHost { .. })
    }

    /// Local screens follow the match role, including replicas of a server
    /// that has no window. Solo and rehearsals have no remote host.
    #[cfg(feature = "multiplayer")]
    pub(super) const fn windowed_host(&self) -> bool {
        match self.mode {
            SessionMode::MatchHost { listen } => listen,
            SessionMode::MatchGuest { windowed_host, .. } => windowed_host,
            SessionMode::Solo | SessionMode::Replay(_) => true,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            SessionMode::Trial(_) => true,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn join_match(&mut self, windowed_host: bool) {
        self.mode = SessionMode::MatchGuest {
            windowed_host,
            stay: GuestStay::Unbound,
        };
        self.network.connection.connected(SessionState::Joining {
            progress: "Contacting the host",
        });
    }

    /// A frame sees the player bound on this link, never a later occupant of the seat.
    #[cfg(feature = "multiplayer")]
    pub(super) const fn match_screen(&self) -> Option<MatchScreen> {
        match self.mode {
            SessionMode::MatchHost { listen: true } => {
                Some(MatchScreen::Seated(crate::Player::FIRST))
            }
            SessionMode::MatchHost { listen: false } => Some(MatchScreen::NoWindow),
            SessionMode::MatchGuest {
                stay: GuestStay::Seated(player),
                ..
            } => Some(MatchScreen::Seated(player)),
            SessionMode::MatchGuest { .. } => Some(MatchScreen::Loading),
            SessionMode::Solo | SessionMode::Replay(_) => None,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            SessionMode::Trial(_) => None,
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) const fn screen_save_role(&self) -> crate::save::params::ScreenSaveRole {
        use crate::save::params::ScreenSaveRole;
        if !self.windowed_host() {
            ScreenSaveRole::WindowlessMatch
        } else if matches!(self.mode, SessionMode::MatchGuest { .. }) {
            ScreenSaveRole::Guest
        } else {
            ScreenSaveRole::Local
        }
    }

    #[cfg(feature = "multiplayer")]
    pub(super) const fn local_stay(&self) -> Option<crate::Player> {
        match &self.mode {
            SessionMode::MatchHost { listen: true } => Some(crate::Player::FIRST),
            SessionMode::MatchGuest { stay, .. } => stay.player(),
            _ => None,
        }
    }

    /// A fresh link starts without a player, even before its first packet.
    #[cfg(all(feature = "multiplayer", thrum_play))]
    pub(super) fn relink_guest(&mut self) {
        let SessionMode::MatchGuest { stay, .. } = &mut self.mode else {
            unreachable!("only a guest can replace its link");
        };
        *stay = GuestStay::Unbound;
    }

    /// Bind the first confirmed player. Only the same stay can return on this link.
    #[cfg(feature = "multiplayer")]
    pub(super) fn bind_guest(&mut self, slot: Option<usize>) -> Option<crate::Player> {
        let candidate = slot.and_then(|seat| self.confirmed_player(seat));
        let SessionMode::MatchGuest { stay, .. } = &mut self.mode else {
            unreachable!("only a guest can accept a seat from a host");
        };
        if let Some(held) = stay.player()
            && candidate != Some(held)
        {
            *stay = GuestStay::Waiting(held);
            return None;
        }
        let player = candidate?;
        *stay = GuestStay::Seated(player);
        Some(player)
    }

    #[cfg(all(feature = "multiplayer", thrum_play))]
    pub(super) fn leave_match(&mut self) -> Vec<u64> {
        self.world.attached_mut().stop_prediction();
        self.mode = SessionMode::Solo;
        self.network.connection.return_home();
        self.network.abandon_orders()
    }

    pub(super) fn begin_replay(&mut self, playback: recording::Playback) {
        self.mode = SessionMode::Replay(ReplayState::Reading(Box::new(playback)));
    }

    pub(super) const fn replaying(&self) -> bool {
        matches!(
            self.mode,
            SessionMode::Replay(ReplayState::Reading(_) | ReplayState::Refused(_))
        )
    }

    pub(super) const fn replay_finished(&self) -> bool {
        matches!(self.mode, SessionMode::Replay(ReplayState::Stopped))
    }

    /// Reading, stopped and refused playback all own the input boundary.
    /// Only a deliberate handoff can admit live mutations again.
    pub(super) fn require_live_input(&self, action: &str) -> crate::Result {
        if matches!(self.mode, SessionMode::Replay(_)) {
            return Err(crate::Error::invalid(
                action,
                "a recording owns this tick. Take over the game before changing it",
            ));
        }
        Ok(())
    }

    pub(super) fn resume_after_replay(&mut self) {
        if self.replay_finished() {
            self.mode = SessionMode::Solo;
        }
    }

    pub(super) fn replay_input(&mut self) -> crate::Result<Option<recording::ReplayStep>> {
        match &mut self.mode {
            SessionMode::Replay(ReplayState::Reading(cursor)) => cursor.read(self.world.attached()),
            SessionMode::Replay(ReplayState::Refused(why)) => Err(crate::Error::invalid(
                "recording",
                format!("playback stopped. {why}"),
            )),
            _ => Ok(None),
        }
    }

    pub(super) fn settle_replay(&mut self, result: &crate::Result) {
        let SessionMode::Replay(ReplayState::Reading(cursor)) = &self.mode else {
            return;
        };
        if let Err(why) = result {
            self.mode = SessionMode::Replay(ReplayState::Refused(why.to_string().into()));
        } else if cursor.at_end() {
            self.resume_controls();
            self.mode = SessionMode::Replay(ReplayState::Stopped);
        }
    }

    /// The trace will own the cursor. The live clock has no claim on it.
    #[cfg(all(
        feature = "dev",
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn take_for_trace(&mut self) -> Option<recording::Playback> {
        match std::mem::replace(&mut self.mode, SessionMode::Replay(ReplayState::Stopped)) {
            SessionMode::Replay(ReplayState::Reading(cursor)) => Some(*cursor),
            other => {
                self.mode = other;
                None
            }
        }
    }
    pub(super) const fn mode(&self) -> &SessionMode {
        &self.mode
    }
    #[cfg(feature = "dev")]
    pub(super) fn diagnostics(&self) -> &crate::fault::Diagnostics {
        &self.diagnostics
    }
    /// A direct send promises admission on the next committed tick. A carried turn
    /// already owns some of that tick, even before the devices are sampled.
    pub(super) fn queue_command(
        &mut self,
        readers: &crate::input::command::CommandReaders,
        sender: crate::Player,
        command: impl crate::Command,
    ) -> crate::Delivery {
        #[cfg(feature = "dev")]
        let reserved = if let Some(turn) = &self.record.carried {
            let Some(world) = self.local() else {
                return crate::Delivery::Closed;
            };
            turn.command_count(world.tick())
        } else {
            0
        };
        #[cfg(not(feature = "dev"))]
        let reserved = 0;
        self.controls
            .queue_command(readers, sender, command, reserved)
    }

    /// A branch keeps its committed inputs. Pending screen events and
    /// next-tick requests belong to the branch that has just been left.
    pub(super) fn discard_branch_inputs(&mut self) {
        self.controls.discard_staged();
        self.record.screen_events.clear();
    }

    pub(super) fn controls(&self) -> &InputQueue {
        &self.controls
    }
    pub(super) fn controls_mut(&mut self) -> &mut InputQueue {
        &mut self.controls
    }
    pub(super) fn services(&self) -> &SessionServices {
        &self.services
    }
    pub(super) fn services_mut(&mut self) -> &mut SessionServices {
        &mut self.services
    }
    #[cfg(feature = "multiplayer")]
    pub(super) fn network(&self) -> &MatchState {
        &self.network
    }
    #[cfg(feature = "multiplayer")]
    pub(super) fn network_mut(&mut self) -> &mut MatchState {
        &mut self.network
    }
}

impl RunSession {
    /// File writes can complete between ticks. Give their notices and the
    /// other output failures to one consumer at a time.
    pub(super) fn take_output_warnings(&mut self) -> Vec<String> {
        let mut warnings = self.saves.storage.take_notices();
        warnings.append(&mut self.warnings);
        // File completion can happen after the last picture or before a headless tick.
        if let Some(why) = self.services.settings_storage.failure() {
            warnings.push(format!("T0316: settings could not be kept: {why}."));
        }
        if let Some(why) = self.services.bindings_store.failure() {
            warnings.push(format!("T0316: controls could not be kept: {why}."));
        }
        warnings
    }
}

impl RunSession {
    /// A peer handle can step its world. Only a host confirmation can
    /// authorize a guest profile, and never a guest checkpoint.
    pub(super) const fn owns_local_saves(&self) -> bool {
        match self.mode {
            SessionMode::Solo => true,
            SessionMode::Replay(_) => false,
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            SessionMode::Trial(_) => true,
            #[cfg(feature = "multiplayer")]
            SessionMode::MatchHost { .. } => true,
            #[cfg(feature = "multiplayer")]
            SessionMode::MatchGuest { .. } => false,
        }
    }

    const fn local_policy(&self, digest: bool) -> CommitPolicy {
        CommitPolicy {
            checkpoints: self.owns_local_saves(),
            digest,
        }
    }

    /// A trace, replay or replica receives an input without owning the
    /// checkpoint. Only a host can admit a checkpoint along this route.
    pub(super) fn advance_admitted(
        &mut self,
        input: crate::run::input::AdmittedInput<'_>,
        publish: bool,
    ) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
        #[cfg(feature = "multiplayer")]
        let checkpoints = self.hosts_match();
        #[cfg(not(feature = "multiplayer"))]
        let checkpoints = false;
        let policy = CommitPolicy {
            checkpoints,
            digest: false,
        };
        self.world
            .attached_mut()
            .advance(input, publish, policy, &mut self.outputs)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn advance_guess(
        &mut self,
        input: crate::run::input::AdmittedInput<'_>,
        digest: bool,
    ) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
        let policy = CommitPolicy {
            checkpoints: false,
            digest,
        };
        self.world
            .attached_mut()
            .advance(input, false, policy, &mut self.outputs)
    }

    pub(super) fn step(&mut self, digest: bool) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
        let policy = self.local_policy(digest);
        let input = crate::run::input::AdmittedInput::check(&self.controls.inputs)?;
        self.world
            .attached_mut()
            .advance(input, self.mode.has_viewer(), policy, &mut self.outputs)
    }

    pub(super) fn replay_next(&mut self) -> crate::Result<bool> {
        let policy = self.local_policy(false);
        self.world
            .attached_mut()
            .replay_next(policy, &mut self.outputs)
    }

    pub(super) fn emit_edit(&mut self) {
        self.world.attached_mut().emit(
            false,
            CommitPolicy {
                digest: false,
                checkpoints: false,
            },
            &mut self.outputs,
        );
    }
}

impl RunSession {
    pub(super) fn resume_controls(&mut self) {
        self.controls
            .sampler
            .resume(&self.world.attached().state().players.input);
    }

    pub(super) fn apply_edit(
        &mut self,
        operation: crate::runtime::Operation,
    ) -> crate::Result<bool> {
        self.world
            .attached_mut()
            .apply_edit(operation, &self.controls.inputs)
    }

    pub(super) fn seal(
        &mut self,
        page: std::sync::Arc<thrum_core::sim::PublicationPage>,
    ) -> crate::runtime::PublishedWorld {
        let world = self.world.attached();
        self.outputs.seal(world.authority(), world.runtime(), page)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn confirmed_picture(
        &mut self,
    ) -> Option<std::sync::Arc<crate::runtime::PublishedContext>> {
        let tick = self.network.unconfirmed.last_confirmed()?;
        let state = self.world.attached().state_at(tick)?;
        Some(self.outputs.confirmed(state))
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn confirm_guess(&mut self, tick: u64) -> Option<(EventBuffers, Option<u64>)> {
        let local = self.local_stay();
        let world = self.world.attached();
        let state = world.state_at(tick)?;
        let confirmed = self.network.unconfirmed.confirm(tick)?;
        self.saves
            .confirm_guest_profiles(state, tick, world.oldest_tick(), local);
        Some(confirmed)
    }

    #[cfg(feature = "multiplayer")]
    fn confirmed_player(&self, seat: usize) -> Option<crate::Player> {
        let (state, _) = self
            .network
            .unconfirmed
            .confirmed_state(self.world.attached())?;
        let entry = state.players.roster.occupant(seat)?;
        (entry.status != crate::PlayerStatus::Bot).then_some(entry.player)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn confirm_match_saves(&mut self) {
        let host = self.hosts_match();
        let local = self.local_stay();
        let world = self.world.attached();
        if let Some((state, tick)) = self.network.unconfirmed.confirmed_state(world) {
            self.saves
                .storage
                .confirmed_match(state, tick, world.oldest_tick(), host, local);
        }
    }

    pub(super) fn checkpoint(&mut self) -> (&WorldRun, &mut save::Storage) {
        (self.world.attached(), &mut self.saves.storage)
    }

    pub(super) fn admit_transfer(&mut self) {
        self.saves.admit(&mut self.controls.inputs);
    }

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(super) fn bot_turn<'a>(
        &'a mut self,
        player: crate::Player,
        random: &'a mut crate::Random,
    ) -> crate::BotTurn<'a> {
        crate::BotTurn {
            queries: self.world.attached().queries(&self.controls.inputs.roster),
            controls: crate::TestPlayer::for_bot(&mut self.controls.sampler, player),
            inbox: &mut self.inbox,
            random,
        }
    }

    pub(super) fn idle_check(&mut self) -> (&WorldRun, &mut idle::Idle, bool) {
        (
            self.world.attached(),
            &mut self.services.idle,
            self.services.hosted,
        )
    }

    #[cfg(feature = "dev")]
    pub(super) fn tool_controls(&mut self) -> (&WorldRun, &mut InputQueue) {
        (self.world.attached(), &mut self.controls)
    }
}

#[cfg(feature = "multiplayer")]
impl MatchState {
    /// Tickets and unacknowledged values are scoped to one link. The
    /// same player may get a new link but cannot get the old acknowledgements.
    pub(super) fn abandon_orders(&mut self) -> Vec<u64> {
        let tickets: Vec<_> = self.match_settings.abandon().collect();
        #[cfg(feature = "dev")]
        let tickets = {
            let mut all = tickets;
            all.extend(self.edits.abandon());
            all
        };
        tickets
    }
}

#[cfg(feature = "multiplayer")]
impl RunSession {
    pub(super) fn stage_settings(
        &mut self,
        declared: &crate::settings::SharedGroups,
        batch: &mut Vec<crate::input::frame::session::Sample>,
        limit: usize,
    ) -> Vec<(u64, crate::Result)> {
        let refused = self.network.match_settings.stage(
            &self.world.attached().state().resources,
            declared,
            batch,
            limit,
        );
        let mut replies = Vec::new();
        for (ticket, error) in refused {
            if let Some(id) = ticket {
                replies.push((id, Err(error)));
            } else {
                self.warnings.push(error.to_string());
            }
        }
        replies
    }
}
