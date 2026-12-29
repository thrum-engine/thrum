//! Compile declarations, then enter and present any number of independent worlds.
//! This is the one composition point for the SDK and its optional host services.

#[cfg(not(thrum_flat))]
use super::Art;
#[cfg(all(feature = "dev", feature = "multiplayer"))]
use super::dev;
#[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
use super::dev_string;
use super::{
    Description, Game, GameDefinition, Launch, Presentation, RecordingState, RulesModule,
    RunSession, SaveCoordinator, SessionMode, TestGame, WorldRun, assets, crew, input, recording,
    reload, restart, save, screen, seating,
};
#[cfg(feature = "multiplayer")]
use super::{Multiplayer, multiplayer, session};
use crate::{
    Error, Result,
    frame::{
        FrameTable, ViewerScreen,
        events::{EventRing, Keep},
    },
    player::TickInputs,
    prefab::Catalog,
    rule::{RuleNames, access::Column},
    runtime::{
        Authority, AuthorityState, Candidate, EventBuffers, Operation, TripOutputs, ValueRef,
        operation_result,
    },
    scene::{Definition, Names, Program},
    settings::For,
};
use std::{any::TypeId, num::NonZeroUsize, sync::Arc};
use thrum_core::{WorldEpoch, sim::RuntimeHistory};

impl Game {
    #[expect(
        clippy::too_many_lines,
        reason = "validate the declarations in dependency order, before opening any slot or entering any scene"
    )]
    pub(super) fn compile(
        self,
        value: ValueRef,
        epoch: crate::ids::Epoch,
    ) -> Result<(Arc<GameDefinition>, Launch)> {
        // The service and page addresses are refused at startup on every target.
        #[cfg(feature = "multiplayer")]
        if let Some(options) = &self.description.multiplayer {
            options.validate_addresses(&self.description)?;
        }
        #[cfg(feature = "multiplayer")]
        let match_declaration = self
            .description
            .multiplayer
            .as_ref()
            .map(|_| multiplayer::identity::describe(&self))
            .transpose()?;
        let Description {
            labels,
            #[cfg(not(thrum_flat))]
            scenery,
            name,
            scenes,
            mut columns,
            resources,
            capacity,
            look,
            #[cfg(feature = "dev")]
            look_made,
            theme,
            local_players,
            rate,
            library_set,
            prefabs,
            rules_module,
            persisted,
            captures,
            save_setup,
            #[cfg(feature = "multiplayer")]
            multiplayer,
            #[cfg(feature = "multiplayer")]
            lobby_start,
            #[cfg(feature = "multiplayer")]
            mut lobby_checkpoint,
            #[cfg(feature = "multiplayer")]
            lobby_setup,
            #[cfg(feature = "multiplayer")]
            lobby_selector,
            content,
            fixtures,
            #[cfg(feature = "dev")]
            active_content,
            settings,
            local_settings,
            shared_settings,
            #[cfg(feature = "dev")]
            dev_key,
            #[cfg(feature = "dev")]
                playtests: _,
        } = self.description;
        if rate == 0 || rate > 1_000_000_000 {
            return Err(Error::refused(
                "T0200",
                name,
                "invalid tick rate",
                "Use a positive tick rate of at most one billion ticks per second.",
            ));
        }
        #[cfg(feature = "multiplayer")]
        if let Some(selector) = &lobby_selector {
            selector.check(rules_module)?;
            if lobby_setup.is_none_or(|wire| wire.kind != selector.setup.kind) {
                return Err(Error::invalid(
                    "Lobby",
                    "the Start selector and host panel use different setup types",
                ));
            }
        }
        let scenes = scenes.into_iter().collect::<Result<Vec<_>>>()?;
        settings.into_iter().collect::<Result<()>>()?;
        for (_, scene) in &scenes {
            scene.tiles.validate()?;
            if scene.camera.is_some_and(crate::Camera2d::follows_level) && !scene.has_level() {
                return Err(Error::refused(
                    "T0214",
                    scene.label,
                    "the camera says .inside_level() and the scene has no level",
                    "Give the scene a level with scene.tiles(..), or name the camera's rectangle with .inside(rect).",
                ));
            }
        }
        crate::scene::check::kind::scenes(&scenes, look.is_some())?;
        crate::scene::check::unread::accepted(&scenes)?;
        save::check_progress(
            &persisted,
            resources
                .iter()
                .chain(scenes.iter().flat_map(|(_, scene)| &scene.resources)),
        )?;
        let characters = scenes
            .iter()
            .try_for_each(|(_, scene)| crate::scene::check::kind::characters(scene));
        #[cfg(not(thrum_flat))]
        let files = || scenes.iter().flat_map(|(_, scene)| &scene.files);
        #[cfg(not(thrum_flat))]
        let shaped = |prefab: u128| files().any(|file| file.shapes(prefab));
        #[cfg(thrum_flat)]
        let shaped = |_: u128| false;
        let prefabs = Catalog::compile(prefabs, library_set, &shaped)?;
        #[cfg(not(thrum_flat))]
        let mut property_names = crate::content::PropertyNames::default();
        #[cfg(not(thrum_flat))]
        files().try_for_each(|file| file.check(&prefabs, &mut property_names))?;
        let initial_values = std::iter::once(value.as_ref()).chain(
            resources
                .iter()
                .chain(scenes.iter().flat_map(|(_, scene)| &scene.resources))
                .chain(scenes.iter().flat_map(|(scene, _)| &scene.phase_values))
                .map(Arc::as_ref),
        );
        let compile_content = || {
            let embedded = rules_module.and_then(RulesModule::content);
            #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
            let live_content = dev_string("thrumContent");
            #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
            let embedded = embedded.or(live_content.as_deref());
            let embedded = embedded
                .map(serde_json::from_str)
                .transpose()
                .map_err(|error| Error::invalid("embedded content", error.to_string()))?;
            let catalog = crate::content::Catalog::empty(
                labels,
                #[cfg(not(thrum_flat))]
                scenery?,
            );
            catalog.compile(
                content,
                fixtures,
                embedded.as_ref(),
                initial_values,
                &prefabs,
                library_set,
                |glyph| scenes.iter().any(|(_, scene)| scene.tiles.names(glyph)),
            )
        };
        #[cfg(feature = "dev")]
        let content = match active_content {
            Some(content) => content,
            None => compile_content()?,
        };
        #[cfg(not(feature = "dev"))]
        let content = compile_content()?;
        let (names, mut scenes): (Vec<_>, Vec<_>) = scenes.into_iter().unzip();
        #[cfg(any(
            feature = "sound",
            all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            )
        ))]
        let weather = scenes
            .iter()
            .any(|scene| scene.declares_weather(&resources));
        let mut defaults = crate::runtime::Resources::new(epoch);
        for resource in &resources {
            crate::runtime::check_value(resource.as_ref())?;
            defaults.install(resource.as_ref(), false);
        }
        let mut global = defaults.types();
        global.extend(persisted.iter().map(save::Persisted::kind));
        #[cfg(feature = "multiplayer")]
        let profiles = save::profiles(&persisted);
        #[cfg(feature = "multiplayer")]
        if !profiles.is_empty() {
            global.push(TypeId::of::<save::profile::Intake>());
        }
        let mut decoders = save::check_captures(&captures, rules_module, &mut columns)?;
        let _ = &mut decoders;
        #[cfg(feature = "multiplayer")]
        if let Some(checkpoint) = &lobby_checkpoint {
            checkpoint.check(rules_module)?;
            checkpoint.register(&mut decoders, &mut columns);
        }

        let deep = scenes.iter().any(Definition::is_3d);
        let sky_alone = || crate::Camera3d::looking_at([0.0, 2.0, 0.0], [0.0, 8.0, -10.0]);
        let views: Vec<_> = scenes
            .iter()
            .map(|scene| screen::SceneView {
                shader: scene.shader,
                camera: scene.camera.unwrap_or_default(),
                // Every scene of a 3D game has a view, so one with only an interface shows it
                // over the sky, with no edge of the planet across it.
                camera3d: scene.camera3d.or_else(|| deep.then(sky_alone)),
                aimed: scene.camera3d.is_some()
                    || scene
                        .frames
                        .iter()
                        .any(|frame| frame.takes_screen(TypeId::of::<crate::Camera3d>())),
                sky: scene.sky.unwrap_or_default(),
                #[cfg(feature = "dev")]
                lines: scene.lines,
                #[cfg(feature = "dev")]
                setters: scene.setters(),
                ground: scene.ground.clone(),
                acoustics: scene.acoustics.clone().unwrap_or_default(),
                lens: scene.lens,
                finish: screen::Finish {
                    grade: scene.grade,
                    outlined: scene
                        .frames
                        .iter()
                        .any(|frame| frame.needs.iter().any(crate::frame::Need::outlines)),
                },
                music: scene.music,
                background: scene.background.unwrap_or(crate::Color::NIGHT),
                context: scene.context.unwrap_or_default(),
                lighting: scene.lighting,
                players: scene.players,
                split: scene.split.unwrap_or_else(crate::Split::shared),
                max_particles: scene
                    .max_particles
                    .unwrap_or(crate::frame::particle::DEFAULT_MAX_PARTICLES),
                has_max_particles: scene.max_particles.is_some(),
                label: scene.label,
                models: scene.models.clone(),
                leads: names
                    .iter()
                    .enumerate()
                    .filter(|(_, known)| scene.accepts.contains_key(&known.id))
                    .map(|(index, _)| index)
                    .collect(),
            })
            .collect();
        let visible = scenes
            .iter()
            .any(|scene| scene.camera.is_some() || scene.is_3d() || !scene.frames.is_empty());
        if visible {
            let flat = [
                Column::of::<crate::Transform2d>(),
                Column::of::<crate::Shape2d>(),
                Column::of::<crate::Sprite>(),
                Column::of::<crate::Sound>(),
                Column::of::<crate::Light2d>(),
            ];
            for column in flat.into_iter().chain(model_columns(deep)) {
                if !columns
                    .iter()
                    .any(|registered| registered.key == column.key)
                {
                    columns.push(column);
                }
            }
        }
        let party = crate::scene::check::together::Party::of(&scenes, local_players)?;
        let mut frames: Vec<_> = scenes
            .iter_mut()
            .map(|scene| std::mem::take(&mut scene.frames))
            .collect();
        let mut assets = rules_module
            .map(assets::Assets::load)
            .transpose()?
            .unwrap_or_default();
        #[cfg_attr(
            target_arch = "wasm32",
            expect(unused_mut, reason = "native fallback loads from assets directory")
        )]
        let mut effects = std::mem::take(&mut assets.effects);
        #[cfg(not(target_arch = "wasm32"))]
        if effects.is_empty()
            && let Ok(root) = std::env::current_dir()
        {
            let assets_dir = root.join("assets");
            effects = crate::frame::particle::load_effects_from_dir(&assets_dir)?;
        }
        // The SDK registers the mix for every game with sound, and particle amount for games with effects.
        let mut local_settings = local_settings;
        let mix = crate::settings::Local::of::<crate::Mix>(For::Player);
        if frames
            .iter()
            .any(|frames| ViewerScreen::makes_sound(frames))
            && !local_settings.iter().any(|local| local.kind == mix.kind)
        {
            local_settings.push(mix);
        }
        let particles_setting =
            crate::settings::Local::of::<crate::frame::particle::Particles>(For::Player);
        if (!effects.is_empty() || views.iter().any(|view| view.has_max_particles))
            && !local_settings
                .iter()
                .any(|local| local.kind == particles_setting.kind)
        {
            local_settings.push(particles_setting);
        }
        if frames.iter().flatten().any(crate::frame::menu::is_used) {
            for own in crate::frame::menu::own_options() {
                if !local_settings.iter().any(|local| local.kind == own.kind) {
                    local_settings.push(own);
                }
            }
        }
        let frame_columns: Vec<_> = frames
            .iter()
            .flatten()
            .flat_map(|callback| callback.columns.iter().copied())
            .collect();
        for column in &frame_columns {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(*column);
            }
        }
        let reads_events = frames
            .iter()
            .flatten()
            // What draws in 3D can name an entity that went in this tick.
            .any(|callback| {
                callback.reads_events || callback.needs.iter().any(crate::frame::Need::draws3d)
            });
        let (mut program, mut registry, systems) = Program::compile(
            Names(names),
            scenes,
            epoch,
            columns,
            &global,
            rate,
            prefabs,
            content,
            rules_module,
            #[cfg(all(
                feature = "dev",
                thrum_play,
                any(target_os = "macos", target_arch = "wasm32")
            ))]
            library_set,
        )?;
        characters?;
        for (scene, frames) in frames.iter().enumerate() {
            crate::scene::check::frames(&program, scene, frames, &global)?;
        }
        #[cfg(feature = "multiplayer")]
        let match_seats = multiplayer.as_ref().map(Multiplayer::seat_limit);
        #[cfg(not(feature = "multiplayer"))]
        let match_seats = None;
        #[cfg(feature = "dev")]
        {
            // A live rebuild can reuse content under a different rules
            // module. Source and file names belong to this program alone.
            #[cfg(not(thrum_flat))]
            program.layers.include(&property_names.layers);
            if let Some(rules) = rules_module {
                for name in rules.layers {
                    program.layers.keep(name);
                }
            }
        }
        let local_players = party.seats(&program.input, match_seats)?;
        if local_players.most > 1 && visible {
            for frames in &mut frames {
                let card = crate::frame::seats::card;
                frames.push(crate::__derive::FrameFunction::<_>::compile(card).primary());
            }
        }
        if visible {
            let labels = frames.iter().flatten().any(|frame| frame.uses_ui);
            register_picture_columns(&mut registry, frame_columns, deep, labels)?;
        }
        #[cfg(not(thrum_flat))]
        if !visible {
            for column in body_columns(&registry).into_iter().flatten() {
                (column.publish)(
                    &mut registry,
                    column.key == Column::of::<crate::Transform3d>().key,
                )?;
            }
        }
        #[cfg(all(
            thrum_play,
            not(thrum_flat),
            any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
        ))]
        let cars = registry.holds(Column::of::<crate::Car>().key);
        let blueprint =
            thrum_core::sim::RuntimeBlueprint::compile(registry, systems).map_err(|why| {
                Error::refused(
                    "T0200",
                    &name,
                    why.to_string(),
                    "Correct the game description and retry.",
                )
            })?;
        program.save_decoders = decoders;
        #[cfg(feature = "multiplayer")]
        {
            program.lobby_setup = lobby_setup;
            program.profiles = profiles;
        }
        #[cfg(feature = "multiplayer")]
        {
            program.continue_scene = lobby_checkpoint
                .as_mut()
                .and_then(multiplayer::lobby::Continue::take_selector);
        }
        #[cfg(feature = "multiplayer")]
        let match_identity = match_declaration
            .map(|mut identity| {
                identity.action_wire(&program);
                identity.finish(&program.prefabs, &program.content)
            })
            .transpose()?;
        #[cfg(not(thrum_flat))]
        let linked = crate::library::constructors(library_set);
        #[cfg(not(thrum_flat))]
        let art = Art {
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            cars,
            figures: linked.get(),
            cloths: linked.get(),
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            models: linked.get(),
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            drawn: frames
                .iter()
                .find_map(|callbacks| ViewerScreen::draws3d(callbacks))
                .map(|declaration| declaration.host),
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            bank: (!cfg!(thrum_flat)
                && views.iter().any(|view| view.camera3d.is_some())
                && views.iter().any(|view| view.sky.cloud_height().is_some()))
            .then_some(thrum_render::cloud_sea::Bank::default),
        };
        let definition = Arc::new(GameDefinition {
            program: Arc::new(program),
            blueprint,
            defaults,
            persisted: persisted.into(),
            #[cfg(feature = "multiplayer")]
            lobby_checkpoint,
            #[cfg(feature = "dev")]
            dev_key,
            #[cfg(not(thrum_flat))]
            assets,
            local_settings,
            effects: Arc::new(effects),
            players: local_players,
            look: look.unwrap_or_default(),
            visible,
            reads_events,
            #[cfg(any(
                feature = "sound",
                all(
                    thrum_play,
                    any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
                )
            ))]
            weather,
            #[cfg(not(thrum_flat))]
            art,
            name,
            #[cfg(feature = "dev")]
            look_made,
            rules_digest: rules_module.and_then(RulesModule::digest),
            #[cfg(any(
                feature = "sound",
                all(
                    feature = "dev",
                    thrum_play,
                    any(target_os = "macos", target_arch = "wasm32")
                )
            ))]
            rules_module,
            capacity: capacity as usize,
            captures,
            frames: FrameTable::new(frames),
            views,
            theme,
            shared_settings,
            #[cfg(feature = "multiplayer")]
            multiplayer,
            #[cfg(feature = "multiplayer")]
            match_identity,
            #[cfg(feature = "multiplayer")]
            lobby_start,
            #[cfg(feature = "multiplayer")]
            lobby_selector,
        });
        Ok((
            definition,
            Launch {
                value,
                overrides: Vec::new(),
                setup: save_setup,
                crew: self.crew,
                mode: self.mode,
            },
        ))
    }
}

/// Scene entry has committed. Neither the screen nor a live connection has been installed.
struct Started {
    world: WorldRun,
    storage: save::Storage,
    mode: SessionMode,
    sampler: input::Sampler,
    events: Option<EventRing>,
    inbox: EventBuffers,
    initial_image: Option<reload::ReloadImage>,
    initial_entry: Option<recording::Start>,
    reload_outcome: Option<reload::ReloadOutcome>,
    restart_warning: Option<String>,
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
        let program = &self.program;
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
        let mut state = AuthorityState::seeded(seed, self.defaults.clone());
        for value in overrides {
            crate::runtime::check_value(value.as_ref())?;
            program
                .content
                .check_value(value.as_ref(), || value.label().to_owned())?;
            state.resources.install(value.as_ref(), false);
        }
        entry.restore_counts(&mut state);
        let storage = setup.start(
            Arc::clone(&self.persisted),
            &self.shared_settings,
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
            value,
            overrides,
            setup,
            crew,
            mut mode,
        } = launch;
        let program = &self.program;
        let Initial {
            mut state,
            mut storage,
            operation,
            restart_warning,
        } = self.initial(value, seed, setup, overrides, entry)?;
        let _ = &mut storage;
        let mut runtime = self
            .blueprint
            .start_with_rule_boundaries(
                WorldEpoch(0),
                self.capacity,
                thrum_core::sim::PublicationLane::Inline,
            )
            .map_err(|why| {
                Error::refused(
                    "T0200",
                    &self.name,
                    why.to_string(),
                    "Correct the game description and retry.",
                )
            })?;
        runtime.set_crew_policy(crew.unwrap_or_else(|| crew::interactive(None)));
        let bound = program.bind(&runtime);
        let mut events = self.reads_events.then(EventRing::default);
        state.presentation = self.visible;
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
            seat_limit: self.multiplayer.as_ref().map(Multiplayer::seat_limit),
            ..Candidate::for_program(&authority.program, self.capacity)
        };
        let mut initial_image: Option<reload::ReloadImage> = None;
        let mut reload_outcome: Option<reload::ReloadOutcome> = None;
        let mut installed_image = false;
        match entry {
            restart::Entry::ReplayImage(image) => {
                let new_shape = reload::WorldShape::from_parts(
                    self.capacity,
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
                authority.state.presentation = self.visible;
                authority.operation = Operation::Tick;
                runtime.publish_initial(&mut authority, &mut candidate);
                initial_image = Some(image.clone());
                installed_image = true;
            }
            restart::Entry::Reload(handoff) => {
                let new_shape = reload::WorldShape::from_parts(
                    self.capacity,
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
                        authority.state.presentation = self.visible;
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
                && let Some(checkpoint) = &self.lobby_checkpoint
            {
                checkpoint.seed(
                    &mut authority,
                    &mut storage,
                    entry.reports_lobby_checkpoint(),
                );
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
        let history = RuntimeHistory::new(&runtime, &authority, history_ticks);
        let mut sampler = input::Sampler::new(authority.program.input.clone());
        if installed_image {
            sampler.resume(&authority.state.players.input);
        }
        let initial_entry = if installed_image {
            None
        } else {
            self.rules_digest.and_then(|_| {
                recording::Start::new(
                    seed,
                    &authority.state,
                    storage.starting.clone(),
                    entry.starts_without_player(),
                )
            })
        };
        Ok(Started {
            world: WorldRun {
                global_resources,
                runtime,
                authority,
                candidate,
                history,
                manual_names: RuleNames::default(),
                history_ticks,
            },
            storage,
            mode,
            inbox,
            sampler,
            events,
            initial_image,
            initial_entry,
            reload_outcome,
            restart_warning: if installed_image {
                None
            } else {
                restart_warning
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
            world,
            storage,
            mode,
            inbox,
            sampler,
            events,
            initial_image,
            initial_entry,
            reload_outcome,
            restart_warning,
        } = self.enter(launch, seed, history_ticks, entry)?;
        let installed_image = initial_image.is_some();
        let mut outputs = TripOutputs::default();
        let published = super::PublishedPair::new(outputs.seal(
            &world.authority,
            &world.runtime,
            world.runtime.latest().expect("initial publication"),
        ));
        let mut game = TestGame {
            session: RunSession {
                idle: super::idle::Idle::default(),
                #[cfg(feature = "multiplayer")]
                connection: multiplayer::screen::MatchConnection::default(),
                warnings: Vec::new(),
                outputs,
                #[cfg(feature = "multiplayer")]
                unconfirmed: session::UnconfirmedGuessRing::default(),
                mode,
                inbox,
                restart_warning,
                #[cfg(feature = "dev")]
                level_behind: None,
                #[cfg(feature = "dev")]
                held_before: Vec::new(),
                #[cfg(all(
                    feature = "dev",
                    thrum_play,
                    any(target_os = "macos", target_arch = "wasm32")
                ))]
                dev_entry: self.rules_module.and_then(|m| m.entry),
                reload_outcome,
                pending_commands: Vec::new(),
                inputs: TickInputs::default(),
                sampler,
                input_scene: None,
                pretended: Vec::new(),
                pads_made: 0,
                hosted: false,
                settings_storage: crate::settings::Storage::default(),
                bindings_store: crate::save::file::KeptFile::default(),
                #[cfg(feature = "multiplayer")]
                match_screen: None,
                #[cfg(feature = "dev")]
                dev_link: None,
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                dev_access: dev::Access::Solo,
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                pending_match_settings: std::collections::VecDeque::new(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                in_flight_setting_replies: std::collections::VecDeque::new(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                pending_match_edits: std::collections::VecDeque::new(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                in_flight_edit_replies: std::collections::VecDeque::new(),
                #[cfg(all(feature = "dev", feature = "multiplayer"))]
                match_network: dev::MatchNetworkState::default(),
                #[cfg(feature = "dev")]
                dev_key: self.dev_key,
                world: super::seat::WorldSeat::new(world),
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
            },
            definition: Arc::clone(self),
            presentation: Presentation::new(
                published,
                events,
                self.look,
                Arc::clone(&self.effects),
                self.local_settings.clone(),
            ),
        };
        #[cfg(not(thrum_flat))]
        game.presentation
            .primary_mut()
            .figures
            .know(&self.assets, &self.art);
        game.presentation.primary_mut().seats.seating = seating::Seating::new(self.players);
        #[cfg(feature = "multiplayer")]
        {
            game.session.connection.enabled = game.definition.multiplayer.is_some();
            game.session.connection.service = game
                .definition
                .multiplayer
                .as_ref()
                .and_then(Multiplayer::service_line)
                .zip(game.definition.match_identity)
                .map(|(line, identity)| (line, multiplayer::service::rule_set_hex(identity)));
        }
        if installed_image {
            game.presentation.install_local_settings();
            if matches!(entry, restart::Entry::Reload(_)) {
                let clamps = game.clamp_settings_after_reload()?;
                if let Some(outcome) = &mut game.session.reload_outcome {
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
        if game.definition.rules_digest.is_some() {
            game.session.record.initial_digest = Some(game.digest());
        }
        Ok(game)
    }
}

/// What a 3D game's pictures read besides a 2D game's. A 2D game keeps none of them, so its saves
/// and recordings hold what they always have.
fn model_columns(deep: bool) -> impl Iterator<Item = Column> {
    deep.then(|| {
        [
            Column::of::<crate::Transform3d>(),
            Column::of::<crate::Model>(),
            Column::of::<crate::Light3d>(),
            Column::of::<crate::Figure>(),
            Column::of::<crate::Socket>(),
        ]
    })
    .into_iter()
    .flatten()
}

#[cfg(not(thrum_flat))]
fn body_columns(registry: &thrum_core::sim::ComponentRegistry) -> [Option<Column>; 5] {
    let columns = [
        Column::of::<crate::Figure>(),
        Column::of::<crate::Socket>(),
        Column::of::<crate::Collider3d>(),
        Column::of::<crate::Model>(),
        Column::of::<crate::Transform3d>(),
    ];
    let needed = registry.holds(columns[0].key) || registry.holds(columns[1].key);
    columns.map(|column| (needed && registry.holds(column.key)).then_some(column))
}

/// Publish what pictures read, in every world a game runs: its first and the one a match hands it.
fn register_picture_columns(
    registry: &mut thrum_core::sim::ComponentRegistry,
    frame_columns: impl IntoIterator<Item = Column>,
    deep: bool,
    labels: bool,
) -> Result {
    let pose = Column::of::<crate::Transform2d>();
    (pose.publish)(registry, true)?;
    let mut selected = vec![pose.key];
    let flat = [
        Column::of::<crate::Shape2d>(),
        Column::of::<crate::Sprite>(),
        Column::of::<crate::Sound>(),
        Column::of::<crate::Light2d>(),
    ];
    // Only a game that steps them has a place for cars, for doors, which are heard shut, and for walkers, who
    // carry lamps.
    #[cfg(not(thrum_flat))]
    let stepped = [
        Column::of::<crate::Car>(),
        Column::of::<crate::Door3d>(),
        Column::of::<crate::Walker3d>(),
    ];
    #[cfg(not(thrum_flat))]
    let stepped = stepped.map(|column| (deep && registry.holds(column.key)).then_some(column));
    // A label can stand on a body even when the frame function did
    // not query its shape. Select existing colliders without adding
    // anything to the authority schema.
    let extents = [
        (labels, Column::of::<crate::Collider2d>()),
        #[cfg(not(thrum_flat))]
        (deep, Column::of::<crate::Collider3d>()),
        (deep, Column::of::<crate::View3d>()),
    ]
    .map(|(needed, column)| (needed && registry.holds(column.key)).then_some(column));
    let own = frame_columns
        .into_iter()
        .chain(model_columns(deep))
        .chain(extents.into_iter().flatten());
    #[cfg(not(thrum_flat))]
    let own = own
        .chain(stepped.into_iter().flatten())
        .chain(body_columns(registry).into_iter().flatten());
    for column in own.chain(flat) {
        if !selected.contains(&column.key) {
            // A picture shows both between the last two ticks.
            let temporal = [
                Column::of::<crate::Transform3d>().key,
                #[cfg(not(thrum_flat))]
                Column::of::<crate::Car>().key,
            ]
            .contains(&column.key);
            (column.publish)(registry, temporal)?;
            selected.push(column.key);
        }
    }
    Ok(())
}
