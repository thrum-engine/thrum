//! Validate all declarations together, before opening storage or entering a scene.

use crate::game::assets;
#[cfg(feature = "multiplayer")]
use crate::game::definition::MatchPlan;
#[cfg(not(thrum_flat))]
use crate::game::screen::recipe::Art;
use {
    crate::game::definition::{Build, ViewPlan, WorldPlan},
    crate::game::host::handle::GameDefinition,
    crate::game::screen::recipe::{Finish, FrameSchedule, SceneView},
};
mod program;
#[cfg(feature = "multiplayer")]
use crate::game::{Multiplayer, multiplayer};
use crate::{
    Error, Result,
    definition::resources::ResourceLayout,
    execution::program::Program,
    frame::{FrameTable, ViewerScreen},
    game::host::scene::definition::Definition,
    prefab::Catalog,
    rule::access::Column,
    runtime::ValueRef,
    scene::Names,
    settings::For,
};
use std::{any::TypeId, sync::Arc};
use {
    crate::game::host::description::{Description, Launch},
    crate::game::save,
    crate::{Game, RulesModule},
};

impl Game {
    #[expect(
        clippy::too_many_lines,
        reason = "validate the declarations in dependency order, before opening any slot or entering any scene"
    )]
    pub(in crate::game) fn compile(
        self,
        value: ValueRef,
        epoch: crate::ids::Epoch,
    ) -> Result<(Arc<GameDefinition>, Launch)> {
        // The service and page addresses are refused at startup on every target.
        #[cfg(feature = "multiplayer")]
        if let Some(options) = &self.description.multiplayer {
            options.validate_addresses(&self.description.name)?;
        }
        #[cfg(feature = "multiplayer")]
        let match_declaration = self
            .description
            .multiplayer
            .as_ref()
            .map(|_| super::matches::identity::describe(&self))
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
            selector.check(rules_module.map(RulesModule::source))?;
            if lobby_setup.is_none_or(|wire| wire.kind != selector.setup.kind) {
                return Err(Error::invalid(
                    "Lobby",
                    "the Start selector and host panel use different setup types",
                ));
            }
        }
        let scenes = scenes.into_iter().collect::<Result<Vec<_>>>()?;
        settings.into_iter().collect::<Result<()>>()?;
        // Setup and ready actions share the recording's settings list.
        let shared_settings = crate::settings::SharedGroups::compile(
            shared_settings,
            #[cfg(feature = "multiplayer")]
            std::iter::once(crate::names::registered::<multiplayer::lobby::ReadyMarks>())
                .chain(lobby_setup.map(|setup| setup.name)),
        )?;
        for (_, scene) in &scenes {
            scene.plan.tiles.validate()?;
            ResourceLayout::declared(epoch, &scene.plan.resources)?;
            if scene.camera.is_some_and(crate::Camera2d::follows_level) && !scene.plan.has_level() {
                return Err(Error::refused(
                    "T0214",
                    scene.plan.label,
                    "the camera says .inside_level() and the scene has no level",
                    "Give the scene a level with scene.tiles(..), or name the camera's rectangle with .inside(rect).",
                ));
            }
        }
        crate::game::host::scene::check::kind::scenes(&scenes, look.is_some())?;
        crate::game::host::scene::check::unread::accepted(&scenes)?;
        save::check_progress(
            &persisted,
            resources
                .iter()
                .chain(scenes.iter().flat_map(|(_, scene)| &scene.plan.resources)),
            ResourceLayout::declared(epoch, &resources)?,
        )?;
        let characters = scenes
            .iter()
            .try_for_each(|(_, scene)| crate::game::host::scene::check::kind::characters(scene));
        #[cfg(not(thrum_flat))]
        let files = || scenes.iter().flat_map(|(_, scene)| &scene.plan.files);
        #[cfg(not(thrum_flat))]
        let shaped = |prefab: u128| files().any(|file| file.shapes(prefab));
        #[cfg(thrum_flat)]
        let shaped = |_: u128| false;
        let prefabs =
            Catalog::compile(prefabs, library_set, &shaped, crate::physics::check_prefab)?;
        #[cfg(not(thrum_flat))]
        let mut property_names = crate::content::PropertyNames::default();
        #[cfg(not(thrum_flat))]
        files().try_for_each(|file| {
            file.check(&prefabs, &mut property_names, crate::physics::placed_fault)
        })?;
        let initial_values = std::iter::once(value.as_ref()).chain(
            resources
                .iter()
                .chain(scenes.iter().flat_map(|(_, scene)| &scene.plan.resources))
                .chain(scenes.iter().flat_map(|(scene, _)| &scene.phase_values))
                .map(Arc::as_ref),
        );
        let compile_content = || {
            let embedded = rules_module.and_then(RulesModule::content);
            #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
            let live_content = crate::library::page::content();
            #[cfg(all(feature = "dev", thrum_play, target_arch = "wasm32"))]
            let embedded = embedded.or(live_content.as_deref());
            let embedded = embedded
                .map(serde_json::from_str)
                .transpose()
                .map_err(|error| Error::invalid("embedded content", error.to_string()))?;
            crate::content::Catalog::empty(
                labels,
                #[cfg(not(thrum_flat))]
                scenery?,
            )
            .compile(
                content,
                fixtures,
                embedded.as_ref(),
                initial_values,
                &prefabs,
                library_set,
                |glyph| {
                    scenes
                        .iter()
                        .any(|(_, scene)| scene.plan.tiles.names(glyph))
                },
            )
        };
        let content = compile_content()?;
        let (names, mut scenes): (Vec<_>, Vec<_>) = scenes.into_iter().unzip();
        let names = Names::compile(names, epoch)?;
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
            crate::data::value::check_value(resource.as_ref())?;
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
        let mut decoders = save::check_captures(
            &captures,
            rules_module.map(RulesModule::source),
            &mut columns,
        )?;
        let _ = &mut decoders;
        #[cfg(feature = "multiplayer")]
        if let Some(checkpoint) = &lobby_checkpoint {
            checkpoint.check(rules_module.map(RulesModule::source))?;
            checkpoint.register(&mut decoders, &mut columns)?;
        }

        let deep = scenes.iter().any(Definition::is_3d);
        let sky_alone = || crate::Camera3d::looking_at([0.0, 2.0, 0.0], [0.0, 8.0, -10.0]);
        let views: Vec<_> = scenes
            .iter()
            .map(|scene| SceneView {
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
                ground: scene.plan.ground.clone(),
                acoustics: scene.acoustics.clone().unwrap_or_default(),
                lens: scene.lens,
                finish: Finish {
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
                players: scene.plan.players,
                split: scene.split.unwrap_or_else(crate::Split::shared),
                max_particles: scene
                    .max_particles
                    .unwrap_or(crate::frame::particle::DEFAULT_MAX_PARTICLES),
                has_max_particles: scene.max_particles.is_some(),
                label: scene.plan.label,
                models: scene.models.clone(),
                leads: names
                    .ordered()
                    .iter()
                    .enumerate()
                    .filter(|(_, known)| scene.plan.accepts.contains_key(&known.id))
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
        let party = crate::game::host::scene::check::together::Party::of(&scenes, local_players)?;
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
                callback.reads_events
                    || callback
                        .needs
                        .iter()
                        .any(|need| need.id == TypeId::of::<crate::Draw3d<'static>>())
            });
        let (mut program, mut registry, systems) = Program::compile(
            names,
            shared_settings,
            scenes.into_iter().map(|scene| scene.plan),
            epoch,
            columns,
            &global,
            rate,
            prefabs,
            content,
            rules_module.map(RulesModule::source),
            #[cfg(all(
                feature = "dev",
                thrum_play,
                any(target_os = "macos", target_arch = "wasm32")
            ))]
            library_set,
        )?;
        characters?;
        for (scene, frames) in frames.iter().enumerate() {
            crate::game::host::scene::check::frames(&program, scene, frames, &global)?;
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
            drawn: frames.iter().find_map(|callbacks| {
                ViewerScreen::initializer::<crate::frame::draw3d::writer::UsesDraw3d>(callbacks)
            }),
            #[cfg(all(
                thrum_play,
                any(target_os = "macos", target_os = "ios", target_arch = "wasm32")
            ))]
            bank: (!cfg!(thrum_flat)
                && views.iter().any(|view| view.camera3d.is_some())
                && views.iter().any(|view| view.sky.cloud_height().is_some()))
            .then_some(thrum_render::cloud_sea::Bank::default),
        };
        let definition = GameDefinition::assemble(
            WorldPlan {
                program: Arc::new(program),
                blueprint,
                defaults,
                persisted: persisted.into(),
                capacity: capacity as usize,
                captures,
            },
            ViewPlan {
                assets: Arc::new(assets),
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
                schedule: FrameSchedule {
                    #[cfg(not(thrum_flat))]
                    art,
                    frames: FrameTable::new(frames),
                    views,
                },
                theme,
            },
            Build {
                name,
                #[cfg(feature = "dev")]
                look_made,
                rules_digest: rules_module.and_then(RulesModule::digest),
                #[cfg(feature = "dev")]
                dev_key,
                #[cfg(feature = "dev")]
                first: self.first,
            },
            #[cfg(feature = "multiplayer")]
            MatchPlan {
                multiplayer,
                match_identity,
                lobby_start,
                lobby_selector,
                lobby_checkpoint,
            },
        );
        Ok((
            definition,
            Launch {
                #[cfg(feature = "dev")]
                diagnostics: self.diagnostics,
                value,
                #[cfg(all(feature = "dev", not(target_arch = "wasm32")))]
                trial_settings: std::collections::BTreeMap::new(),
                setup: save_setup,
                crew: self.crew,
                mode: self.mode,
            },
        ))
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
