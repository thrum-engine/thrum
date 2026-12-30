//! Admission, recording and output for a run. A rules trip borrows the world
//! and the output buffers together and returns them before the next admission.

use std::any::TypeId;
#[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
use std::collections::HashMap;

#[cfg(feature = "multiplayer")]
pub(super) mod settings;

#[cfg(all(feature = "dev", feature = "multiplayer"))]
mod edits;

pub(super) enum SessionMode {
    Solo,
    Replay,
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    Trial(EventCounterTap),
    #[cfg(feature = "multiplayer")]
    MatchHost {
        listen: bool,
    },
    #[cfg(feature = "multiplayer")]
    MatchGuest {
        windowed_host: bool,
    },
}

impl SessionMode {
    /// Count fresh emissions as they leave the world, before any inbox is
    /// drained. A trial with nobody to read payloads never owns their bytes.
    pub(super) fn deliver(&mut self, fresh: impl Iterator<Item = (TypeId, usize)>) -> bool {
        #[cfg(any(not(feature = "dev"), target_arch = "wasm32"))]
        drop(fresh);
        match self {
            Self::Solo | Self::Replay => true,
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
            Self::Solo | Self::Replay => true,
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

#[cfg(feature = "multiplayer")]
use super::multiplayer;
#[cfg(feature = "dev")]
use super::{GameDefinition, dev};
use super::{
    RecordingState, SaveCoordinator, WorldRun, idle, input, recording, reload, save, seat,
};
use crate::{
    run::input::TickInputs,
    runtime::{EventBuffers, TripOutputs},
};
/// A worker can run the admitted input and return the trip. Only this
/// module can assemble the world, input and outputs or separate them again.
#[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
pub(super) struct Trip {
    borrower: seat::Borrower,
    world: Box<WorldRun>,
    input: Box<TickInputs>,
    policy: crate::runtime::CommitPolicy,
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
        policy: crate::runtime::CommitPolicy,
    ) -> Trip {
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
    pub(super) initial_image: Option<reload::ReloadImage>,
    pub(super) initial_entry: Option<recording::Start>,
    pub(super) reload_outcome: Option<reload::ReloadOutcome>,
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
    #[cfg(feature = "dev")]
    dev_link: Option<Box<crate::dev::Connection>>,
    world: seat::WorldSeat<WorldRun>,
    record: RecordingState,
    saves: SaveCoordinator,

    controls: InputQueue,
    services: SessionServices,
    #[cfg(feature = "multiplayer")]
    network: MatchState,
}

/// Events and controls staged for the next admission.
pub(super) struct InputQueue {
    pub(super) pending_commands: Vec<crate::input::command::Message>,
    pub(super) inputs: TickInputs,
    pub(super) sampler: input::Sampler,
    pub(super) input_scene: Option<u64>,
    /// The pads a test or a tool plugged in, beside those of the machine.
    pub(super) pretended: Vec<(crate::PadId, crate::__derive::PadReading)>,
    pub(super) pads_made: u64,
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
    pub(super) held_before: Vec<dev::holds::Held>,
    pub(super) reload_outcome: Option<reload::ReloadOutcome>,
    pub(super) hosted: bool,
    pub(super) settings_storage: crate::settings::Storage,
    pub(super) bindings_store: crate::save::file::KeptFile,
    #[cfg(feature = "dev")]
    pub(super) dev_key: Option<crate::Key>,
    /// Suppress repeated diagnostics about the running world.
    pub(super) idle: idle::Idle,
}

/// The connection and the ordered requests still awaiting confirmation.
#[cfg(feature = "multiplayer")]
pub(super) struct MatchState {
    #[cfg(feature = "multiplayer")]
    pub(super) match_screen: Option<multiplayer::MatchScreen>,
    #[cfg(feature = "multiplayer")]
    pub(super) connection: multiplayer::screen::MatchConnection,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pub(super) dev_access: dev::Access,
    #[cfg(feature = "multiplayer")]
    pub(super) match_settings: settings::MatchSettings,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    edits: edits::MatchEdits,
    #[cfg(all(feature = "dev", feature = "multiplayer"))]
    pub(super) match_network: dev::MatchNetworkState,
    #[cfg(feature = "multiplayer")]
    pub(super) unconfirmed: UnconfirmedGuessRing<EventBuffers>,
}
impl RunSession {
    pub(super) fn new(#[cfg(feature = "dev")] definition: &GameDefinition, entry: Opening) -> Self {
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
            #[cfg(feature = "dev")]
            dev_link: None,
            world: seat::WorldSeat::new(world),
            record: RecordingState {
                displaced: recording::Displaced::default(),
                #[cfg(feature = "dev")]
                trace_live: None,
                #[cfg(all(
                    feature = "dev",
                    thrum_ui,
                    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
                ))]
                trace_session: None,
                screen_events: Vec::new(),
                recording: None,
                #[cfg(feature = "dev")]
                edits: 0,
                #[cfg(any(
                    all(thrum_play, target_os = "macos"),
                    all(feature = "dev", not(target_arch = "wasm32"))
                ))]
                recorded_file: None,
                replay_finished: false,
                audience: recording::Audience::Maker,
                playback: None,
                #[cfg(feature = "dev")]
                carried: None,
                initial_digest: None,
                initial_entry,
                initial_image,
            },
            saves: SaveCoordinator {
                storage,
                restore: None,
            },
            controls: InputQueue {
                pending_commands: Vec::new(),
                inputs: TickInputs::default(),
                sampler,
                input_scene: None,
                pretended: Vec::new(),
                pads_made: 0,
            },
            services: SessionServices {
                restart_warning,
                #[cfg(feature = "dev")]
                level_behind: None,
                #[cfg(feature = "dev")]
                held_before: Vec::new(),
                reload_outcome,
                hosted: false,
                settings_storage: crate::settings::Storage::default(),
                bindings_store: crate::save::file::KeptFile::default(),
                #[cfg(feature = "dev")]
                dev_key: definition.dev_key(),
                idle: idle::Idle::default(),
            },
            #[cfg(feature = "multiplayer")]
            network: MatchState {
                #[cfg(feature = "multiplayer")]
                match_screen: None,
                #[cfg(feature = "multiplayer")]
                connection: multiplayer::screen::MatchConnection::default(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                dev_access: dev::Access::Solo,
                #[cfg(feature = "multiplayer")]
                match_settings: settings::MatchSettings::default(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                edits: edits::MatchEdits::default(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                match_network: dev::MatchNetworkState::default(),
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
    pub(super) fn mode_mut(&mut self) -> &mut SessionMode {
        &mut self.mode
    }
    pub(super) const fn mode(&self) -> &SessionMode {
        &self.mode
    }
    #[cfg(feature = "dev")]
    pub(super) fn diagnostics(&self) -> &crate::fault::Diagnostics {
        &self.diagnostics
    }
    #[cfg(feature = "dev")]
    pub(super) fn set_link(&mut self, link: Option<Box<crate::dev::Connection>>) {
        self.dev_link = link;
        #[cfg(any(target_os = "ios", target_arch = "wasm32"))]
        if let Some(link) = &mut self.dev_link {
            link.observe(&self.diagnostics);
        }
    }
    #[cfg(feature = "dev")]
    pub(super) fn link(&self) -> Option<&crate::dev::Connection> {
        self.dev_link.as_deref()
    }
    #[cfg(feature = "dev")]
    pub(super) fn link_mut(&mut self) -> &mut Option<Box<crate::dev::Connection>> {
        &mut self.dev_link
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
        warnings
    }
}

impl RunSession {
    pub(super) fn advance(
        &mut self,
        input: crate::run::input::AdmittedInput<'_>,
        publish: bool,
        policy: crate::runtime::CommitPolicy,
    ) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
        self.world
            .attached_mut()
            .advance(input, publish, policy, &mut self.outputs)
    }

    pub(super) fn step(
        &mut self,
        policy: crate::runtime::CommitPolicy,
    ) -> crate::Result<thrum_core::sim::RuntimeEndpoint> {
        let input = crate::run::input::AdmittedInput::check(&self.controls.inputs)?;
        self.world
            .attached_mut()
            .advance(input, self.mode.has_viewer(), policy, &mut self.outputs)
    }

    pub(super) fn replay_next(&mut self) -> crate::Result<bool> {
        self.world.attached_mut().replay_next(&mut self.outputs)
    }
    pub(super) fn emit_edit(&mut self) {
        self.world.attached_mut().emit(
            false,
            crate::runtime::CommitPolicy {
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
    pub(super) fn confirm_guess(
        &mut self,
        tick: u64,
        local: Option<crate::Player>,
    ) -> Option<(EventBuffers, Option<u64>)> {
        let world = self.world.attached();
        let state = world.state_at(tick)?;
        let confirmed = self.network.unconfirmed.confirm(tick)?;
        self.saves
            .confirm_guest_profiles(state, tick, world.oldest_tick(), local);
        Some(confirmed)
    }

    #[cfg(feature = "multiplayer")]
    pub(super) fn confirm_match_saves(&mut self, host: bool, local: Option<crate::Player>) {
        let world = self.world.attached();
        self.saves.storage.confirmed_match(
            world.state(),
            world.tick(),
            world.oldest_tick(),
            host,
            local,
        );
    }

    pub(super) fn checkpoint(&mut self) -> (&WorldRun, &mut save::Storage) {
        (self.world.attached(), &mut self.saves.storage)
    }

    pub(super) fn transfer(&mut self) -> (&mut Option<save::Transfer>, &mut TickInputs) {
        (&mut self.saves.restore, &mut self.controls.inputs)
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
    pub(super) fn tool_controls(
        &mut self,
    ) -> Option<(&WorldRun, &mut InputQueue, &mut crate::dev::Connection)> {
        let link = self.dev_link.as_deref_mut()?;
        Some((self.world.attached(), &mut self.controls, link))
    }

    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(super) fn tool_profile(&mut self) -> Option<(&mut WorldRun, &mut crate::dev::Connection)> {
        let link = self.dev_link.as_deref_mut()?;
        Some((self.world.attached_mut(), link))
    }
}

#[cfg(all(feature = "multiplayer", thrum_play))]
impl MatchState {
    /// Returning to solo also cancels ordinary screen actions that have
    /// no tool ticket. Only live tool requests need a refusal.
    pub(super) fn leave_screen(&mut self) -> Vec<u64> {
        self.match_screen = None;
        self.match_settings.abandon().collect()
    }
}

#[cfg(feature = "multiplayer")]
impl RunSession {
    pub(super) fn stage_settings(
        &mut self,
        declared: &[crate::settings::Shared],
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
