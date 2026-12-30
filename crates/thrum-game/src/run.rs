//! The live deterministic world. A history always follows its own runtime.
//! Between-tick edits, replay and committed advances all publish through this owner.

use crate::{
    Result,
    player::RosterChange,
    rule::RuleNames,
    run::input::{AdmittedInput, TickInputs},
    runtime::{
        Authority, AuthorityState, Candidate, CommitPolicy, Operation, TripOutputs, history_error,
        operation_result,
    },
};
use std::num::NonZeroUsize;
use thrum_core::sim::{GameRuntime, RuntimeHistory};

pub(crate) mod assembly;
pub(crate) mod bindings;
#[cfg(feature = "multiplayer")]
pub(crate) mod births;
pub(crate) mod dispatch;
pub(crate) mod edits;
pub(crate) mod events;
pub(crate) mod input;
#[cfg(feature = "dev")]
pub(crate) mod makers;
pub(crate) mod members;
pub(crate) mod requests;
#[cfg(feature = "multiplayer")]
pub(crate) mod restore;
mod roster;
pub(crate) mod scratch;
#[cfg(feature = "dev")]
pub(crate) mod trace;

/// One deterministic world. A history always belongs to the runtime and permissions that produced it.
pub(crate) struct WorldRun {
    global_resources: crate::runtime::Resources,
    runtime: GameRuntime<Authority>,
    authority: Authority,
    candidate: Candidate,
    history: RuntimeHistory<AuthorityState, TickInputs>,
    manual_names: RuleNames,
    history_ticks: NonZeroUsize,
}

impl WorldRun {
    pub(crate) fn new(
        global_resources: crate::runtime::Resources,
        runtime: GameRuntime<Authority>,
        authority: Authority,
        candidate: Candidate,
        history_ticks: NonZeroUsize,
    ) -> Self {
        let history = RuntimeHistory::new(&runtime, &authority, history_ticks);
        Self {
            global_resources,
            runtime,
            authority,
            candidate,
            history,
            history_ticks,
            manual_names: RuleNames::default(),
        }
    }

    pub(crate) fn state(&self) -> &AuthorityState {
        &self.authority.state
    }
    pub(crate) fn runtime(&self) -> &GameRuntime<Authority> {
        &self.runtime
    }
    pub(crate) fn authority(&self) -> &Authority {
        &self.authority
    }
    pub(crate) fn candidate(&self) -> &Candidate {
        &self.candidate
    }
    pub(crate) fn tick(&self) -> u64 {
        self.runtime.tick()
    }
    pub(crate) fn read(&self) -> thrum_core::sim::WorldRead<'_> {
        self.runtime.read()
    }
    pub(crate) fn latest(&self) -> Option<std::sync::Arc<thrum_core::sim::PublicationPage>> {
        self.runtime.latest()
    }
    pub(crate) fn oldest_tick(&self) -> u64 {
        self.history.oldest_tick()
    }
    pub(crate) fn history_ticks(&self) -> NonZeroUsize {
        self.history_ticks
    }
    pub(crate) fn global_resources(&self) -> &crate::runtime::Resources {
        &self.global_resources
    }

    pub(crate) fn check_manual(
        &self,
        name: &str,
        identity: std::any::TypeId,
        origin: crate::rule::RuleOrigin,
    ) -> Result {
        self.manual_names.check(name, identity, origin)
    }
    pub(crate) fn remember_manual(
        &mut self,
        name: &'static str,
        identity: std::any::TypeId,
        origin: crate::rule::RuleOrigin,
    ) {
        self.manual_names.remember(name, identity, origin);
    }

    /// The caller has already checked the complete image against the session identity.
    /// No earlier candidate or interpolated history may survive its installation.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn install_image(
        &mut self,
        mut runtime: GameRuntime<Authority>,
        state: AuthorityState,
    ) {
        self.authority.bound = self.authority.program.bind(&runtime);
        self.authority.state = state;
        self.authority.inputs = TickInputs::default();
        self.candidate = Candidate {
            notes: thrum_core::noted::Notes::default(),
            control_emissions: self.candidate.control_emissions.take(),
            newborns: self.candidate.newborns.take(),
            seat_limit: self.candidate.seat_limit,
            ..Candidate::for_program(&self.authority.program, runtime.read().capacity())
        };
        runtime.publish_initial(&mut self.authority, &mut self.candidate);
        self.runtime = runtime;
        self.rebaseline();
    }

    /// A trial can resume from a kept world without keeping any session services alive.
    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    pub(crate) fn restore_twin(
        &mut self,
        capture: &thrum_core::sim::RuntimeCapture,
        state: &AuthorityState,
    ) -> Result {
        self.runtime
            .restore_published_twin(capture)
            .map_err(|why| crate::Error::invalid("kept world", why.to_string()))?;
        self.authority.state.clone_from(state);
        self.authority.operation = Operation::Tick;
        self.runtime
            .publish_initial(&mut self.authority, &mut self.candidate);
        self.rebaseline();
        self.candidate
            .discard_levels_before(self.history.oldest_tick());
        Ok(())
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn refresh_entities(&mut self) {
        self.candidate.entities_valid = false;
        self.candidate.list_entities(&self.runtime.read());
    }

    /// A guest may already be showing a later tick. Read the confirmed
    /// resources directly, without restoring, sampling or running a rule.
    #[cfg(feature = "multiplayer")]
    pub(crate) fn state_at(&self, tick: u64) -> Option<&AuthorityState> {
        let behind = self.history.latest_tick().checked_sub(tick)?;
        self.history.state_behind(usize::try_from(behind).ok()?)
    }

    /// All runs, including predictions, commit through the same history.
    /// A failed attempt can recycle scratch but cannot displace the future.
    pub(crate) fn advance(
        &mut self,
        input: AdmittedInput<'_>,
        publish: bool,
        policy: CommitPolicy,
        out: &mut TripOutputs,
    ) -> Result<thrum_core::sim::RuntimeEndpoint> {
        let input = input.value();
        self.candidate
            .discard_levels_before(self.history.oldest_tick());
        let result = if publish {
            self.history.step(
                &mut self.runtime,
                &mut self.authority,
                &mut self.candidate,
                input,
            )
        } else {
            self.history.step_unpublished(
                &mut self.runtime,
                &mut self.authority,
                &mut self.candidate,
                input,
            )
        };
        self.candidate.end_motion();
        result.map_err(history_error)?;
        self.emit(publish, policy, out);
        Ok(self.runtime.endpoint())
    }

    pub(crate) fn emit(&mut self, publish: bool, policy: CommitPolicy, out: &mut TripOutputs) {
        out.commit(
            &self.runtime,
            &self.authority,
            &mut self.candidate,
            publish,
            policy,
        );
    }

    pub(crate) fn replay_next(&mut self, out: &mut TripOutputs) -> Result<bool> {
        self.candidate
            .discard_levels_before(self.history.oldest_tick());
        let stepped =
            self.history
                .replay_next(&mut self.runtime, &mut self.authority, &mut self.candidate);
        self.candidate.end_motion();
        let committed = stepped.map_err(history_error)?;
        if committed {
            self.emit(
                true,
                CommitPolicy {
                    checkpoints: true,
                    digest: false,
                },
                out,
            );
        }
        Ok(committed)
    }

    pub(crate) fn apply_edit(&mut self, operation: Operation, input: &TickInputs) -> Result<bool> {
        // Between-tick rules can see only the committed roster, but they
        // cannot take a seat already promised for the next tick.
        for change in &input.roster {
            if let RosterChange::Join { seat, .. } = *change {
                self.candidate.reserved_seats[seat] = true;
            }
        }
        self.authority.operation = operation;
        let result = self.runtime.edit_current_if_changed(
            &mut self.authority,
            &mut self.candidate,
            |authority, candidate| authority.state != candidate.state,
        );
        self.authority.operation = Operation::Tick;
        self.candidate.reserved_seats.fill(false);
        let changed = result.map_err(operation_result)?;
        if changed {
            // The next tick must start from the edited state, even without a host.
            self.rebaseline();
        }
        Ok(changed)
    }

    pub(crate) fn rewind(&mut self, ticks: usize) -> Result {
        self.history
            .rewind(&mut self.runtime, &mut self.authority, ticks)
            .map_err(history_error)
    }

    pub(crate) fn publish_current(&mut self) -> bool {
        self.runtime
            .publish_current_if_available(&mut self.authority, &mut self.candidate)
    }

    fn rebaseline(&mut self) {
        self.history = RuntimeHistory::new(&self.runtime, &self.authority, self.history_ticks);
    }
}

#[cfg(feature = "dev")]
impl WorldRun {
    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn trace_next_tick(&mut self) {
        let mut trace = Box::<trace::RuleTrace>::default();
        trace.previous = self.state().players.input.trace_fields();
        self.candidate.trace = Some(trace);
    }
    #[cfg(all(
        thrum_ui,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn take_trace(&mut self) -> Box<trace::RuleTrace> {
        self.candidate.trace.take().expect("rule observation")
    }
    pub(crate) fn stop_profiling(&mut self) {
        if let Some(profile) = &mut self.authority.profile {
            profile.active = false;
            profile.late = false;
        }
    }
    #[cfg(all(
        thrum_play,
        any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
    ))]
    pub(crate) fn track_hitches(&mut self, notes: &thrum_core::noted::Notes) {
        self.candidate.notes.clone_from(notes);
        let slots = self.authority.program.profile_slots();
        self.authority
            .profile
            .get_or_insert_with(|| {
                let mut profile = crate::dev::Profile::new(slots);
                profile.active = false;
                profile
            })
            .late = true;
    }

    pub(crate) fn time_rules(&mut self, wanted: bool) {
        if !wanted {
            if let Some(profile) = &mut self.authority.profile {
                profile.active = false;
            }
            return;
        }
        let slots = self.authority.program.profile_slots();
        let profile = self
            .authority
            .profile
            .get_or_insert_with(|| crate::dev::Profile::new(slots));
        profile.active = true;
    }
}

impl WorldRun {
    #[cfg(all(thrum_play, any(target_os = "macos", target_os = "ios")))]
    pub(crate) fn prepare_worker_publication(&mut self) {
        self.runtime.prepare_worker_publication();
    }
    pub(crate) fn drain_offer_notices(
        &mut self,
    ) -> impl Iterator<Item = crate::input::offer::OfferNotice> {
        self.candidate.offer_notices.drain(..)
    }
    /// Replacing a guest baseline keeps the observations needed for prediction.
    /// Leaving the match ends their lifetime, including on this same world.
    #[cfg(all(feature = "multiplayer", thrum_play))]
    pub(crate) fn stop_prediction(&mut self) {
        self.candidate.newborns = None;
        self.candidate.control_emissions = None;
    }

    #[cfg(feature = "multiplayer")]
    pub(crate) fn track_prediction(&mut self, births: bool, controls: bool) {
        if births {
            self.candidate.newborns = Some(births::Newborns::default());
        }
        if controls {
            self.candidate.control_emissions = Some(Vec::new());
        }
    }
    #[cfg(all(feature = "multiplayer", thrum_play, target_os = "macos"))]
    pub(crate) fn seed_lobby(&mut self, seed: crate::definition::lobby::LobbyCheckpoint) {
        self.authority.state.resources.replace(seed);
    }
}

#[cfg(test)]
mod tests {
    use super::WorldRun;
    impl WorldRun {
        #[cfg(feature = "dev")]
        pub(crate) fn label_layer(&mut self, label: &str) {
            self.authority.layers.keep(label);
        }
        pub(crate) fn corrupt_identity_counter(&mut self) {
            self.authority.state.next_entity = 0;
        }
        #[cfg(feature = "multiplayer")]
        pub(crate) fn run_serially(&mut self) {
            self.runtime
                .set_crew_policy(thrum_core::sim::CrewPolicy::Serial);
        }
        /// Place the writer between publications while testing a detached reader.
        pub(crate) fn replace_unpublished<T: crate::Data>(&mut self, value: T) {
            self.authority.state.resources.replace(value);
        }
    }
}
