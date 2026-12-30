//! Start each run from one immutable recipe, with independent storage and input.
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
use {
    super::{crew, input, reload, restart, save, seating},
    crate::TestGame,
    crate::game::host::description::Launch,
    crate::game::host::handle::GameDefinition,
    crate::game::session::RunSession,
    crate::presentation::Presentation,
    crate::run::WorldRun,
};

macro_rules! example {
    ($description:literal; $fence:literal; $($code:expr),+ $(,)?) => {
        concat!($description, "\n\n```", $fence, "\n# use thrum::prelude::*;\n",
                $($code, "\n",)+ "```\n")
    };
    ($description:literal, $($code:expr),+ $(,)?) => {
        example!($description; ""; $($code),+)
    };
}

macro_rules! harness_example {
    ($description:literal, $($code:expr),+ $(,)?) => {
        example!($description,
            "# #[derive(Component)] struct Health(u32);",
            "# #[derive(Resource)] struct Score(u32);",
            "# #[derive(Event)] struct Point;",
            "# #[derive(Scene)] struct Finished(u32);",
            "# #[derive(Phase)] enum Stage { Play, Overtime }",
            "# fn play(scene: &mut Scene) {",
            "#     scene.phases(Stage::Play);",
            "#     scene.phase(Stage::Overtime);",
            "#     scene.rules(|mut emit: Emit<Point>| emit.send(Point));",
            "# }",
            "# let mut game = Game::new(\"Example\").tick_rate(1).resource(Score(0))",
            "#     .component::<Health>().scene(play).scene(|_: &mut Scene<Finished>| {})",
            "#     .test().unwrap();",
            $($code),+)
    };
}

pub(in crate::game) mod admission;
pub(crate) mod art;
mod assets;
pub(in crate::game) mod bindings;
#[cfg(feature = "dev")]
mod carried;
mod checked;
mod compile;
mod controls;
pub(crate) mod description;
mod diagnostics;
mod drawing;
mod entry;
#[cfg(not(thrum_flat))]
mod figures;
pub(crate) mod handle;
pub(crate) mod hands;
#[cfg(feature = "sound")]
mod listen;
#[cfg(feature = "multiplayer")]
pub(crate) mod lobby;
#[cfg(feature = "multiplayer")]
pub(crate) mod matches;
pub(crate) mod playtest;
pub(in crate::game) mod recording;
#[cfg(all(feature = "dev", thrum_play, target_os = "macos"))]
mod recovery;
#[cfg(feature = "dev")]
mod retained;
mod saves;
pub(crate) mod scene;
pub(in crate::game) mod screen;
mod screen_events;
mod sent;
mod settings;
mod startup;
#[cfg(all(
    feature = "dev",
    thrum_ui,
    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
))]
pub(in crate::game) mod trace;
mod work;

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
        entry: &restart::Entry,
    ) -> Result<Initial> {
        let program = self.program();
        let restart_warning = entry.select(&mut value, program)?;
        let index = program
            .names()
            .ordered()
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

    #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
    fn apply_trial_settings(
        &self,
        state: &mut AuthorityState,
        trial_settings: &thrum_playtest::protocol::Settings,
    ) -> Result<()> {
        let program = self.program();
        // A recorded entry can supply player options. Edit only the requested
        // fields of that value before the first scene's rules see it.
        if !trial_settings.is_empty() {
            let (overrides, _) = crate::settings::Panel::for_trial(
                state.resources.clone(),
                self.shared_settings(),
                trial_settings,
            )?;
            for value in overrides {
                crate::data::value::check_value(value.as_ref())?;
                program
                    .content
                    .check_value(value.as_ref(), || value.label().to_owned())?;
                state.resources.install(value.as_ref(), false);
            }
        }
        Ok(())
    }

    fn rule_runtime(
        &self,
        crew: Option<thrum_core::sim::CrewPolicy>,
    ) -> Result<thrum_core::sim::GameRuntime<Authority>> {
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
        Ok(runtime)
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
            #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
            trial_settings,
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
        } = self.initial(value, seed, setup, entry)?;
        #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
        self.apply_trial_settings(&mut state, &trial_settings)?;
        let _ = &mut storage;
        let mut runtime = self.rule_runtime(crew)?;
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
                crate::game::recording::Start::new(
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
                screens: handle::Screens::new(None),
            };
            game.settings_panel(true)?;
            return Ok(game);
        }
        let published = crate::presentation::PublishedPair::new(session.first_publication());
        let mut game = TestGame {
            #[cfg(feature = "dev")]
            tools: crate::dev::Tools::default(),
            session,
            definition: Arc::clone(self),
            screens: handle::Screens::new(Some(Box::new(Presentation::new(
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
