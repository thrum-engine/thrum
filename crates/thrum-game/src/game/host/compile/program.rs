//! Turn the authored scenes into a schedule and register its systems in written order.
use std::{any::TypeId, sync::Arc};

use thrum_core::sim::{
    Access, AccessKey, AccessMode, ComponentRegistry, RegisteredSystem, Stage, SystemId, SystemSpec,
};

use crate::{
    Error, Result, Transform2d, Transform3d,
    execution::Rule,
    prefab::{Catalog, Origin},
    rule::{
        RuleNames, RuleOrigin,
        access::{Column, Signature},
    },
    runtime::Authority,
};

use crate::definition::scene::Names;
use crate::execution::{
    callbacks::{Duration, SpawnCallback},
    program::{Program, ScenePlan, Schedule, Slot, SpawnAt, Step},
};
use crate::{
    execution::scene::{Expiry, Plan},
    run::{bindings::STRUCTURE, dispatch::dispatch},
};
impl Step {
    fn register_names(
        &self,
        names: &mut RuleNames,
        origin: RuleOrigin,
        module: Option<crate::definition::registration::RuleSource>,
    ) -> Result {
        let (route, rule) = match self {
            Self::Main(_, _, rule) if rule.control => ("control", rule),
            Self::Main(_, _, rule) => ("rule", rule),
            Self::ExpiryRule(_, _, rule) => ("then_run", rule),
            Self::Exit(_, _, rule) => ("on_exit", rule),
            Self::EnterScene(_, rule) | Self::EnterPhase(_, _, rule) => ("on_enter", rule),
            Self::Length(_, _, Duration::Read(read)) => {
                read.signature.validate_route(read.name, "lasts")?;
                if let Some(module) = module {
                    read.check_module(module, "lasts")?;
                }
                return read.register(names, origin);
            }
            Self::Deal(_, deal) => {
                let read = &deal.0;
                read.signature.validate_route(read.name, "deals")?;
                if let Some(module) = module {
                    read.check_module(module, "scene.deals")?;
                }
                return read.register(names, origin);
            }
            Self::Spawn(_, _, _, spawn) => return spawn.register(names, origin, module),
            _ => return Ok(()),
        };
        rule.invoke
            .signature
            .validate_route(rule.invoke.name, route)?;
        if let Some(module) = module {
            rule.invoke.check_module(module, route)?;
        }
        rule.invoke.register(names, origin)?;
        for condition in &rule.conditions {
            condition.register(names, origin, module)?;
        }
        Ok(())
    }
}
impl Program {
    fn register_scene_columns(
        names: &Names,
        scenes: &mut [ScenePlan],
        main: &[Step],
        columns: &mut Vec<Column>,
        global: &[TypeId],
    ) -> Result {
        for step in main {
            if let Some(scene) = step.scene() {
                let mut providers = global.to_vec();
                providers.extend(scenes[scene].resources.iter().map(|value| value.id()));
                for (name, signature) in step.signatures() {
                    signature.validate(name, &providers, Some(&names.0[scene]))?;
                    let readers = signature.1.iter().map(|reader| reader.kind);
                    scenes[scene].commands.extend(readers);
                    let steps = &mut scenes[scene].steps;
                    steps[0] |= name == crate::definition::steps::STEP_NAME;
                    steps[1] |= name == crate::definition::steps::STEP3D_NAME;
                    if signature.reads_space() {
                        scenes[scene].space_cell.get_or_insert_default();
                    }
                    scenes[scene].space3d |= signature.uses_space3d();
                    for (column, _) in signature.columns() {
                        if !columns.iter().any(|known| known.key == column.key) {
                            columns.push(column);
                        }
                    }
                    if signature.checks_entity_overlap() {
                        scenes[scene].signatures.push((name, signature.clone()));
                    }
                }
            }
        }
        Ok(())
    }

    fn schedule_players(
        scene: usize,
        label: &str,
        spawn: Option<&Arc<SpawnCallback>>,
        rules: Vec<(Option<usize>, Rule)>,
        main: &mut Vec<Step>,
    ) -> Result<Vec<(Option<usize>, &'static str, Signature)>> {
        main.extend(Self::spawn_steps(scene, spawn, SpawnAt::AfterAdmission));
        let mut controls: Vec<(Option<usize>, &'static str, Signature)> = Vec::new();
        for (phase, rule) in rules {
            if rule.control {
                if let Some((_, earlier, _)) = controls
                    .iter()
                    .find(|(other, _, _)| other.is_none() || phase.is_none() || *other == phase)
                {
                    return Err(Error::refused(
                        "T0239",
                        label,
                        format!(
                            "control lines {earlier} and {} can run in the same phase",
                            rule.invoke.name
                        ),
                        "Make one function of them, or move one to scene.rules and read its Inputs there. Control lines for different phases take during(..).",
                    ));
                }
                controls.push((phase, rule.invoke.name, rule.invoke.signature.clone()));
            }
            let changes_players = rule.invoke.signature.mutates_roster();
            main.push(Step::Main(scene, phase, rule));
            if changes_players {
                main.extend(Self::spawn_steps(scene, spawn, SpawnAt::Tick));
            }
        }
        Ok(controls)
    }

    fn spawn_steps(
        scene: usize,
        spawn: Option<&Arc<SpawnCallback>>,
        at: SpawnAt,
    ) -> impl Iterator<Item = Step> + '_ {
        spawn.into_iter().flat_map(move |spawn| {
            (0..crate::player::SEAT_COUNT)
                .map(move |seat| Step::Spawn(scene, seat, at, Arc::clone(spawn)))
        })
    }

    fn schedule_landing_rules(
        steps: &mut Vec<Step>,
        rules: impl IntoIterator<Item = Rule>,
        step: impl Fn(Rule) -> Step,
        scene: usize,
        spawn: Option<&Arc<SpawnCallback>>,
        at: SpawnAt,
    ) {
        for rule in rules {
            let changes_players = rule.invoke.signature.mutates_roster();
            steps.push(step(rule));
            if changes_players {
                steps.extend(Self::spawn_steps(scene, spawn, at));
            }
        }
    }

    fn register_deals(
        scene: usize,
        label: &'static str,
        declared: Vec<crate::__derive::Deal>,
        deal_identities: &mut std::collections::HashMap<&'static str, (TypeId, &'static str)>,
        deals: &mut Vec<Step>,
    ) -> Result<Arc<[(&'static str, TypeId)]>> {
        let mut deal_names = Vec::new();
        for deal in declared {
            let name = deal.0.name;
            let identity = deal.0.identity.id().ok_or_else(|| {
                Error::refused(
                    "T0207",
                    name,
                    "scene.deals cannot name a closure or function pointer",
                    "Write a named function and pass the name directly to scene.deals.",
                )
            })?;
            if let Some(&(first, scene_name)) = deal_identities.get(name)
                && first != identity
            {
                return Err(Error::refused(
                    "T0206",
                    name,
                    format!(
                        "two different functions have this full path in scene.deals: {scene_name} and {label}"
                    ),
                    "Give one of the functions another name.",
                ));
            }
            deal_identities.insert(name, (identity, label));
            if !deal_names.contains(&(name, identity)) {
                deal_names.push((name, identity));
                deals.push(Step::Deal(scene, deal));
            }
        }
        Ok(deal_names.into())
    }

    fn validate_command_budgets(main: &[Step]) -> Result {
        for (rule, signature) in main.iter().flat_map(Step::signatures) {
            for &crate::input::command::CommandReader {
                name,
                max_bytes: size,
                ..
            } in &signature.1
            {
                let limit = crate::input::frame::ACTION_BYTES;
                if size > limit {
                    return Err(Error::refused(
                        "T0231",
                        rule,
                        format!(
                            "command {name} has encoded size {size} bytes, above the {limit}-byte limit"
                        ),
                        "Use smaller or more tightly bounded fields in the command.",
                    ));
                }
            }
        }
        Ok(())
    }

    #[expect(
        clippy::too_many_lines,
        reason = "assemble the scene, phase, admission and landing steps in schedule order"
    )]
    pub(crate) fn compile(
        mut names: Names,
        definitions: impl Iterator<Item = Plan>,
        epoch: crate::ids::Epoch,
        mut columns: Vec<Column>,
        global: &[TypeId],
        rate: u32,
        prefabs: Catalog,
        content: Arc<crate::content::Catalog>,
        rules_module: Option<crate::definition::registration::RuleSource>,
        #[cfg(all(
            feature = "dev",
            thrum_play,
            any(target_os = "macos", target_arch = "wasm32")
        ))]
        library_set: usize,
    ) -> Result<(Self, ComponentRegistry, Vec<RegisteredSystem<Authority>>)> {
        let mut scenes = Vec::new();
        for name in &mut names.0 {
            name.schema = epoch.choose(name.schema, name.former_schema);
        }
        let mut main = vec![Step::Manual];
        let mut expiries = Vec::new();
        let mut exits = Vec::new();
        let mut enters = Vec::new();
        let mut phases = Vec::new();
        let mut deals = Vec::new();
        let mut deal_identities = std::collections::HashMap::new();
        for (scene, definition) in definitions.enumerate() {
            let level_limit = definition.level_limit();
            for value in definition
                .resources
                .iter()
                .chain(&names.0[scene].phase_values)
            {
                crate::data::value::check_value(value.as_ref())?;
            }
            let mut phase_exits = Vec::new();
            let (spawn_after_enter, player_spawn) = definition
                .player_spawn
                .as_ref()
                .map_or((0, None), |(position, spawn)| (*position, Some(spawn)));
            let mut entry = definition.enter.into_iter();
            enters.extend(
                entry
                    .by_ref()
                    .take(spawn_after_enter)
                    .map(|rule| Step::EnterScene(scene, rule)),
            );
            enters.extend(Self::spawn_steps(scene, player_spawn, SpawnAt::SceneEntry));
            Self::schedule_landing_rules(
                &mut enters,
                entry,
                |rule| Step::EnterScene(scene, rule),
                scene,
                player_spawn,
                SpawnAt::SceneEntry,
            );
            let paused_command_readers = definition
                .main
                .iter()
                .filter(|(_, rule)| rule.even_when_paused)
                .flat_map(|(phase, rule)| {
                    rule.invoke
                        .signature
                        .1
                        .iter()
                        .map(|reader| (*phase, reader.kind))
                })
                .collect();
            let controls = Self::schedule_players(
                scene,
                definition.label,
                player_spawn,
                definition.main,
                &mut main,
            )?;
            for (phase, definition) in definition.phases.into_iter().enumerate() {
                let next = match &definition.expiry {
                    Some(Expiry::Phase(next)) => Some(*next),
                    _ => None,
                };
                if definition.duration.is_some() {
                    expiries.push(Step::Expire(scene, phase, next));
                }
                if let Some(Expiry::Run(rules)) = definition.expiry {
                    Self::schedule_landing_rules(
                        &mut expiries,
                        rules,
                        |rule| Step::ExpiryRule(scene, phase, rule),
                        scene,
                        player_spawn,
                        SpawnAt::Expiry(phase),
                    );
                }
                Self::schedule_landing_rules(
                    &mut phase_exits,
                    definition.exit,
                    |rule| Step::Exit(scene, Some(phase), rule),
                    scene,
                    player_spawn,
                    SpawnAt::Exit(Some(phase)),
                );
                if let Some(length) = definition.duration {
                    phases.push(Step::Length(scene, phase, length));
                }
                Self::schedule_landing_rules(
                    &mut phases,
                    definition.enter,
                    |rule| Step::EnterPhase(scene, phase, rule),
                    scene,
                    player_spawn,
                    SpawnAt::PhaseEntry(phase),
                );
            }
            exits.extend(phase_exits);
            Self::schedule_landing_rules(
                &mut exits,
                definition.exit,
                |rule| Step::Exit(scene, None, rule),
                scene,
                player_spawn,
                SpawnAt::Exit(None),
            );
            let space_cell = definition.space_cell;
            if let Some(cell) = space_cell {
                thrum_sim2d::CircleIndex::new(cell.0.0)
                    .map_err(|error| Error::invalid("Space2d cell size", error.to_string()))?;
            }
            let deal_names = Self::register_deals(
                scene,
                definition.label,
                definition.deals,
                &mut deal_identities,
                &mut deals,
            )?;
            scenes.push(ScenePlan {
                space_cell,
                space3d: false,
                #[cfg(not(thrum_flat))]
                floor: crate::level3d::Floor::of(definition.ground.as_ref())?,
                tiles: definition.tiles,
                level_limit,
                label: definition.label,
                resources: definition.resources,
                first_phase: definition.first_phase,
                signatures: Vec::new(),
                commands: Vec::new(),
                steps: [false; 2],
                controls,
                away: definition.away,
                accepts: definition.accepts.into_keys().collect(),
                deals: deal_names,
                paused_command_readers,
            });
        }
        main.extend(expiries);
        main.push(Step::Choose);
        main.extend(exits);
        main.push(Step::Install);
        main.extend(enters);
        main.push(Step::SelectPhase);
        main.extend(phases);
        // Release unread holds after the last reader, before the next
        // visible hand is dealt from the resulting front of each queue.
        main.push(Step::FinishRules);
        main.extend(deals);

        Self::register_scene_columns(&names, &mut scenes, &main, &mut columns, global)?;
        let mut glyph_maps = Vec::new();
        for (index, scene) in scenes.iter_mut().enumerate() {
            let mut providers = global.to_vec();
            providers.extend(scene.resources.iter().map(|value| value.id()));
            for callback in scene.tiles.callbacks() {
                let callback = &callback.invoke;
                let signature = &callback.signature;
                signature.validate(callback.name, &providers, Some(&names.0[index]))?;
                glyph_maps.extend(signature.action_maps());
                if signature.reads_space() {
                    scene.space_cell.get_or_insert_default();
                }
                scene.space3d |= signature.uses_space3d();
                for (column, _) in signature.columns() {
                    if !columns.iter().any(|known| known.key == column.key) {
                        columns.push(column);
                    }
                }
                if signature.checks_entity_overlap() {
                    scene.signatures.push((callback.name, signature.clone()));
                }
            }
        }
        let input = crate::input::frame::Maps::layout(
            main.iter()
                .flat_map(Step::signatures)
                .flat_map(|(_, signature)| signature.action_maps())
                .chain(glyph_maps),
        )?;
        let mut add = |column: Column| {
            if !columns.iter().any(|known| known.key == column.key) {
                columns.push(column);
            }
        };
        // The SDK's own structural columns are available to manual rules.
        add(Column::of::<Transform2d>());
        add(Column::of::<Transform3d>());
        if main.iter().any(|step| {
            matches!(step, Step::Spawn(..))
                || step
                    .signatures()
                    .any(|(_, signature)| signature.mutates_roster())
        }) {
            add(Column::of::<crate::Player>());
        }
        if scenes.iter().any(|scene| scene.space_cell.is_some()) {
            add(Column::of::<crate::Collider2d>());
        }
        #[cfg(not(thrum_flat))]
        if scenes.iter().any(|scene| scene.space3d) {
            add(Column::of::<crate::Collider3d>());
        }
        if !prefabs.is_empty() {
            add(Column::of::<Origin>());
        }
        prefabs.columns(&mut add);
        for scene in &scenes {
            for &(name, ref signature) in &scene.signatures {
                prefabs.check_access(name, signature)?;
            }
        }
        let registry = Self::registry_for(&columns, &scenes, epoch)?;

        Self::validate_command_budgets(&main)?;
        let mut command_readers = Vec::<crate::input::command::CommandReader>::new();
        for reader in main
            .iter()
            .flat_map(Step::signatures)
            .flat_map(|(_, signature)| &signature.1)
        {
            if !command_readers
                .iter()
                .any(|known| known.name == reader.name)
            {
                command_readers.push(*reader);
            }
        }
        let image_readers = main
            .iter()
            .flat_map(Step::signatures)
            .flat_map(|(_, signature)| &signature.2)
            .map(|reader| {
                let (schema, name) = (reader.identity)(epoch);
                ((reader.kind, schema), (reader.id, name, reader.read))
            })
            .collect();
        let (slots, systems, rule_names) =
            Self::bind_schedule(main, &columns, &scenes, rules_module)?;
        Ok((
            Self {
                schedule: Schedule::new(names, slots, scenes, rate),
                epoch,
                command_readers,
                image_readers,
                save_decoders: Vec::new(),
                #[cfg(feature = "multiplayer")]
                continue_scene: None,
                #[cfg(feature = "multiplayer")]
                lobby_setup: None,
                #[cfg(feature = "multiplayer")]
                profiles: Vec::new(),
                columns,
                rule_names,
                prefabs: Arc::new(prefabs),
                #[cfg(feature = "dev")]
                layers: content.layers.clone(),
                content,
                input,
                #[cfg(all(
                    feature = "dev",
                    thrum_play,
                    any(target_os = "macos", target_arch = "wasm32")
                ))]
                library_set,
            },
            registry,
            systems,
        ))
    }

    fn bind_schedule(
        main: Vec<Step>,
        columns: &[Column],
        scenes: &[ScenePlan],
        rules_module: Option<crate::definition::registration::RuleSource>,
    ) -> Result<(Vec<Slot>, Vec<RegisteredSystem<Authority>>, RuleNames)> {
        let mut slots = Vec::new();
        let mut systems = Vec::new();
        let mut rule_names = RuleNames::default();
        for scene in scenes {
            for (index, callback) in scene.tiles.callbacks().enumerate() {
                callback.register(
                    &mut rule_names,
                    RuleOrigin::Scene(
                        scene.label,
                        u32::try_from(index).expect("one glyph per character"),
                    ),
                    rules_module,
                )?;
            }
        }
        for (index, step) in main.into_iter().enumerate() {
            let id = u32::try_from(index).map_err(|_| Error::invalid("scene", "too many rules"))?;
            if let Some(scene) = step.scene() {
                step.register_names(
                    &mut rule_names,
                    RuleOrigin::Scene(scenes[scene].label, id),
                    rules_module,
                )?;
            }
            let writes_structure = matches!(step, Step::Manual | Step::Install)
                || step.signatures().any(|(_, signature)| {
                    signature.edits_entities()
                        || signature.edits_level2d()
                        || signature.mutates_roster()
                });
            let mut accesses = Vec::new();
            if writes_structure {
                accesses.extend(
                    columns
                        .iter()
                        .copied()
                        .map(|column| (column, AccessMode::Write)),
                );
            } else {
                let add_access =
                    |accesses: &mut Vec<(Column, AccessMode)>, column: Column, mode: AccessMode| {
                        if let Some((_, current)) = accesses
                            .iter_mut()
                            .find(|(known, _)| known.key == column.key)
                        {
                            if mode == AccessMode::Write {
                                *current = mode;
                            }
                        } else {
                            accesses.push((column, mode));
                        }
                    };
                for (_, signature) in step.signatures() {
                    for (column, mode) in signature.columns() {
                        add_access(&mut accesses, column, mode);
                    }
                }
                for hooks in crate::physics::bodies(columns) {
                    let [body, collider, at] =
                        [hooks.body, hooks.collider, hooks.transform].map(|column| column());
                    let writes = [body, collider, at].map(|column| {
                        accesses
                            .iter()
                            .any(|&(c, m)| c.key == column.key && m == AccessMode::Write)
                    });
                    let mut reach = |column: Column, mode| {
                        if columns.iter().any(|known| known.key == column.key) {
                            add_access(&mut accesses, column, mode);
                        }
                    };
                    if writes[0] || writes[2] {
                        reach(collider, AccessMode::Read);
                    }
                    if writes[1] || writes[2] {
                        reach(body, AccessMode::Write);
                    }
                    if writes[0] || writes[1] {
                        reach(at, AccessMode::Read);
                    }
                }
            }
            systems.push(Self::registered_system(id, &accesses, writes_structure));
            slots.push(Slot {
                step: Arc::new(step),
                columns: accesses,
                writes_structure,
            });
        }
        Ok((slots, systems, rule_names))
    }

    fn registry_for(
        columns: &[Column],
        scenes: &[ScenePlan],
        epoch: crate::ids::Epoch,
    ) -> Result<ComponentRegistry> {
        let mut registry = ComponentRegistry::default();
        for &column in columns {
            column.register(&mut registry, epoch)?;
        }
        if scenes.iter().any(|scene| scene.space_cell.is_some()) {
            // The grid of each layer is corrected by what a tick writes.
            for column in [
                Column::of::<crate::Collider2d>(),
                Column::of::<Transform2d>(),
                Column::of::<Transform3d>(),
            ] {
                registry.follow(column.key);
            }
        }
        #[cfg(not(thrum_flat))]
        if scenes.iter().any(|scene| scene.space3d) {
            registry.follow(Column::of::<crate::Collider3d>().key);
            registry.follow(Column::of::<Transform3d>().key);
        }
        Ok(registry)
    }

    fn registered_system(
        id: u32,
        columns: &[(Column, AccessMode)],
        writes_structure: bool,
    ) -> RegisteredSystem<Authority> {
        let mut accesses = Signature::accesses(columns);
        if writes_structure {
            accesses.push(Access {
                key: AccessKey::External(STRUCTURE),
                mode: AccessMode::Write,
            });
        }
        RegisteredSystem::direct(
            SystemSpec {
                id: SystemId(id),
                stage: Stage::Simulate,
                accesses,
                after: id.checked_sub(1).map(SystemId).into_iter().collect(),
            },
            dispatch,
        )
    }
}
