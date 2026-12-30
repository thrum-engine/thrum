//! Start each run from one immutable recipe, with independent storage and input.
use super::{
    GameDefinition, Launch, Presentation, RunSession, TestGame, WorldRun, crew, input, recording,
    reload, restart, save, seating,
};
#[cfg(feature = "multiplayer")]
use super::{Multiplayer, multiplayer};
use crate::{
    Error, Result,
    frame::events::{EventRing, Keep},
    run::input::TickInputs,
    runtime::{
        Authority, AuthorityState, Candidate, EventBuffers, Operation, ValueRef, operation_result,
    },
};
use std::{num::NonZeroUsize, sync::Arc};
use thrum_core::WorldEpoch;

pub(crate) mod art;
mod assets;
pub(in crate::game) mod bindings;
mod compile;
mod controls;
mod diagnostics;
mod drawing;
#[cfg(not(thrum_flat))]
mod figures;
pub(crate) mod hands;
#[cfg(feature = "multiplayer")]
pub(crate) mod lobby;
mod saves;
mod settings;

struct Started {
    session: super::session::Opening,
    events: Option<EventRing>,
}

struct Initial {
    state: AuthorityState,
    storage: save::Storage,
    operation: Operation,
    restart_warning: Option<String>,
}

impl GameDefinition {
    fn initial(
        &self,
        mut value: ValueRef,
        seed: u64,
        setup: save::Setup,
        overrides: Vec<ValueRef>,
        entry: &restart::Entry,
    ) -> Result<Initial> {
        let program = self.program();
        let restart_warning = entry.select(&mut value, program)?;
        let index = program
            .names()
            .0
            .iter()
            .position(|known| known.id == value.id())
            .ok_or_else(|| {
                Error::refused(
                    "T0305",
                    value.label(),
                    "the requested initial scene was never registered",
                    "Add its description with Game::scene(..).",
                )
            })?;
        let mut state = AuthorityState::seeded(seed, self.defaults());
        for value in overrides {
            crate::data::value::check_value(value.as_ref())?;
            program
                .content
                .check_value(value.as_ref(), || value.label().to_owned())?;
            state.resources.install(value.as_ref(), false);
        }
        entry.restore_counts(&mut state);
        let storage = setup.start(
            self.persisted(),
            self.shared_settings(),
            &mut state,
            &program.content,
        )?;
        #[cfg(feature = "multiplayer")]
        if !program.profiles.is_empty() {
            state
                .resources
                .install(&save::profile::Intake::default(), false);
        }
        Ok(Initial {
            state,
            storage,
            operation: Operation::Start(index, value),
            restart_warning,
        })
    }

    fn enter(
        &self,
        launch: Launch,
        seed: u64,
        history_ticks: NonZeroUsize,
        entry: &restart::Entry,
    ) -> Result<Started> {
        let Launch {
            #[cfg(feature = "dev")]
            diagnostics,
            value,
            overrides,
            setup,
            crew,
            mut mode,
        } = launch;
        let program = self.program();
        let Initial {
            mut state,
            mut storage,
            operation,
            restart_warning,
        } = self.initial(value, seed, setup, overrides, entry)?;
        let _ = &mut storage;
        let mut runtime = self
            .blueprint()
            .start_with_rule_boundaries(
                WorldEpoch(0),
                self.capacity(),
                thrum_core::sim::PublicationLane::Inline,
            )
            .map_err(|why| {
                Error::refused(
                    "T0200",
                    self.name(),
                    why.to_string(),
                    "Correct the game description and retry.",
                )
            })?;
        runtime.set_crew_policy(crew.unwrap_or_else(|| crew::interactive(None)));
        let bound = program.bind(&runtime);
        let mut events = (mode.has_viewer() && self.reads_events()).then(EventRing::default);
        state.presentation = self.visible();
        state.random.random_runs = program.rule_names.run_counters();
        state.players.input.clone_from(&program.input);
        let global_resources = state.resources.clone();
        let mut authority = Authority {
            #[cfg(feature = "dev")]
            layers: program.layers.clone(),
            #[cfg(feature = "dev")]
            profile: None,
            state,
            operation,
            program: Arc::clone(program),
            bound,
            inputs: TickInputs::default(),
        };
        let mut candidate = Candidate {
            notes: thrum_core::noted::Notes::default(),
            #[cfg(feature = "multiplayer")]
            seat_limit: self.multiplayer().map(Multiplayer::seat_limit),
            ..Candidate::for_program(&authority.program, self.capacity())
        };
        #[cfg(feature = "dev")]
        candidate.execution.observe(diagnostics);
        let mut initial_image: Option<reload::ReloadImage> = None;
        let mut reload_outcome: Option<reload::ReloadOutcome> = None;
        let mut installed_image = false;
        match entry {
            restart::Entry::ReplayImage(image) => {
                let new_shape = reload::WorldShape::from_parts(
                    self.capacity(),
                    &authority.program,
                    &global_resources,
                );
                if let Err(reason) = image.shape.compare(&new_shape) {
                    return Err(Error::invalid("recording", reason));
                }
                let restored = reload::restore_reload_image(&mut runtime, &authority, image)
                    .map_err(|reason| Error::invalid("recording", reason))?;
                authority.state = restored;
                #[cfg(feature = "dev")]
                candidate.give_makers(&mut authority.state, &image.made);
                authority.state.presentation = self.visible();
                authority.operation = Operation::Tick;
                runtime.publish_initial(&mut authority, &mut candidate);
                initial_image = Some(image.clone());
                installed_image = true;
            }
            restart::Entry::Reload(handoff) => {
                let new_shape = reload::WorldShape::from_parts(
                    self.capacity(),
                    &authority.program,
                    &global_resources,
                );
                let attempt = handoff.image.shape.compare(&new_shape).and_then(|()| {
                    reload::restore_reload_image(&mut runtime, &authority, &handoff.image)
                });
                match attempt {
                    Ok(restored) => {
                        authority.state = restored;
                        #[cfg(feature = "dev")]
                        candidate.give_makers(&mut authority.state, &handoff.image.made);
                        authority.state.presentation = self.visible();
                        authority.operation = Operation::Tick;
                        runtime.publish_initial(&mut authority, &mut candidate);
                        initial_image = Some(handoff.image.clone());
                        reload_outcome = Some(reload::ReloadOutcome {
                            kept_world: true,
                            diagnostic: None,
                            restart_warning: None,
                            setting_clamps: Vec::new(),
                        });
                        installed_image = true;
                    }
                    Err(reason) => {
                        if let Some(restart) = &handoff.restart {
                            restart.counts.restore(&mut authority.state);
                        } else {
                            authority.state.entry_counts =
                                Some(crate::runtime::EntryCounts::default());
                        }
                        reload_outcome = Some(reload::ReloadOutcome {
                            kept_world: false,
                            diagnostic: Some(reason),
                            restart_warning: restart_warning.clone(),
                            setting_clamps: Vec::new(),
                        });
                    }
                }
            }
            _ => {}
        }
        let mut inbox = EventBuffers::default();
        if !installed_image {
            runtime.publish_initial(&mut authority, &mut candidate);
            runtime
                .edit_current(&mut authority, &mut candidate)
                .map_err(operation_result)?;
            #[cfg(feature = "multiplayer")]
            if entry.holds_lobby_checkpoint()
                && let Some(checkpoint) = self.lobby_checkpoint()
                && let Some(seed) =
                    checkpoint.seed(&authority, &mut storage, entry.reports_lobby_checkpoint())
            {
                authority.state.resources.replace(seed);
            }
            assert!(runtime.publish_current_if_available(&mut authority, &mut candidate));
            if let Some(events) = &mut events {
                events.push(
                    runtime.tick(),
                    program.rate() as usize,
                    &candidate.events,
                    &candidate.answered,
                    &candidate.departed,
                    Keep::After(&|_| 0),
                );
            }
            if mode.deliver(candidate.events.lengths()) {
                inbox.collect(&mut candidate.events);
            } else {
                candidate.events.clear();
            }
            authority.operation = Operation::Tick;
        }
        let mut sampler = input::Sampler::new(authority.program.input.clone());
        if installed_image {
            sampler.resume(&authority.state.players.input);
        }
        let initial_entry = if installed_image {
            None
        } else {
            self.rules_digest().and_then(|_| {
                recording::Start::new(
                    seed,
                    &authority.state,
                    storage.starting.clone(),
                    entry.starts_without_player(),
                )
            })
        };
        Ok(Started {
            events,
            session: super::session::Opening {
                world: WorldRun::new(
                    global_resources,
                    runtime,
                    authority,
                    candidate,
                    history_ticks,
                ),
                storage,
                mode,
                inbox,
                sampler,
                initial_image,
                initial_entry,
                reload_outcome,
                restart_warning: if installed_image {
                    None
                } else {
                    restart_warning
                },
            },
        })
    }

    pub(super) fn start(
        self: &Arc<Self>,
        launch: Launch,
        seed: u64,
        history_ticks: NonZeroUsize,
        entry: &restart::Entry,
    ) -> Result<TestGame> {
        let Started {
            session: entry_state,
            events,
        } = self.enter(launch, seed, history_ticks, entry)?;
        let installed_image = entry_state.initial_image.is_some();
        let mut session = RunSession::new(
            #[cfg(feature = "dev")]
            self.dev_key(),
            entry_state,
        );
        if !session.mode().has_viewer() {
            let game = TestGame {
                #[cfg(feature = "dev")]
                tools: crate::dev::Tools::default(),
                session,
                definition: Arc::clone(self),
                screens: super::Screens(None),
            };
            game.settings_panel(true)?;
            return Ok(game);
        }
        let published = super::PublishedPair::new(session.first_publication());
        let mut game = TestGame {
            #[cfg(feature = "dev")]
            tools: crate::dev::Tools::default(),
            session,
            definition: Arc::clone(self),
            screens: super::Screens(Some(Box::new(Presentation::new(
                published,
                events,
                self.look(),
                self.effects(),
                self.local_settings(),
            )))),
        };
        #[cfg(not(thrum_flat))]
        game.screens.active_mut().primary_mut().figures.know(
            self.assets(),
            self.art().figures,
            self.art().cloths,
        );
        game.screens.active_mut().primary_mut().seats.seating =
            seating::Seating::new(self.players());
        #[cfg(feature = "multiplayer")]
        {
            game.session.network_mut().connection.enabled = game.definition.multiplayer().is_some();
            game.session.network_mut().connection.service = game
                .definition
                .multiplayer()
                .and_then(Multiplayer::service_line)
                .zip(game.definition.match_identity())
                .map(|(line, identity)| (line, multiplayer::service::rule_set_hex(identity)));
        }
        if installed_image {
            game.screens.active_mut().install_local_settings();
            if matches!(entry, restart::Entry::Reload(_)) {
                let clamps = game.clamp_settings_after_reload()?;
                if let Some(outcome) = &mut game.session.services_mut().reload_outcome {
                    outcome.setting_clamps = clamps;
                }
            } else {
                game.settings_panel_clamping(true).map(drop)?;
            }
        } else {
            game.initialize_settings()?;
        }
        game.record_pose_cuts();
        game.watch_actions();
        game.describe_window();
        game.sync_input_state();
        if game.definition.rules_digest().is_some() {
            game.session.record_mut().initial_digest = Some(game.digest());
        }
        Ok(game)
    }
}
