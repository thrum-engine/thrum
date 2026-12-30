//! Execute the registered rule for one candidate and its issuing world.
#[cfg(feature = "dev")]
mod profile;
use std::sync::Arc;

use thrum_core::sim::{ComponentKey, EditWriter, Executor, SystemId, WorldRead, WorldTxn};

use crate::{
    Error, Result, Tick, TickNumber,
    execution::{Immediate, Invocation, ReadContextParts, Rule, params::Context},
    fault::{self, At},
    rule::access::Bindings,
    run::edits::Changes,
    runtime::{
        Authority, AuthorityState, Candidate, Operation, SceneValue, Transition, despawn_all,
    },
    time::PhaseTicks,
};

use super::bindings::BoundSlot;
use crate::definition::scene::Landing;
use crate::execution::{
    callbacks::Duration,
    program::{Program, SpawnAt, Step},
};
impl Program {
    pub(crate) fn prepare_manual<O>(
        &self,
        invocation: &Invocation<O, Immediate>,
        state: &AuthorityState,
    ) -> Result {
        let signature = &invocation.signature;
        let rule = invocation.name;
        signature.validate_route(rule, "game.run")?;
        signature.validate(
            rule,
            &state.resources.types(),
            self.names().0.get(state.stage.scene),
        )?;
        for (column, _) in signature.columns() {
            if !self.columns.iter().any(|known| known.key == column.key) {
                return Err(crate::rule::access::unregistered(rule, column.name));
            }
        }
        Ok(())
    }

    pub(crate) fn image_scene_layout(
        &self,
        scene: usize,
        globals: &crate::runtime::Resources,
    ) -> Option<(
        crate::runtime::Resources,
        Option<crate::CellSize>,
        crate::Away,
    )> {
        let plan = self.plans().get(scene)?;
        let mut layout = globals.clone();
        layout.remove_scene();
        for resource in &plan.resources {
            layout.install(resource.as_ref(), true);
        }
        Some((layout, plan.space_cell, plan.away))
    }

    fn invoke<O, Mode: Default>(
        &self,
        invocation: &Invocation<O, Mode>,
        stage: Landing,
        call: &mut Call<'_, '_, '_>,
    ) -> Result<O> {
        let world = call.world.read();
        let at = At::rule(invocation.name, call.tick);
        if invocation.signature.needs_entities() {
            call.candidate.list_entities(&world);
            call.candidate.derived.hierarchy_rows.prepare(
                &call.candidate.entities,
                &call.candidate.state.hierarchy.tree,
            );
        }
        // Entities changed since the last check meet this call's queries as the
        // world and family tree stand now, which is what the call is lent. The
        // end of a call leaves them to the runtime's barrier when it staged a
        // world edit, and a step can call more rules before that barrier (a
        // control rule once per player, a deal once per asked player), so each
        // call checks its own queries over them first.
        if !call.candidate.changed_entities.is_empty()
            && invocation.signature.checks_entity_overlap()
        {
            let tree = &call.candidate.state.hierarchy.tree;
            for &entity in &call.candidate.changed_entities {
                if let Some(handle) = world.handle(entity.stable()) {
                    invocation
                        .signature
                        .validate_entity(invocation.name, entity, tree.is_disabled(entity), |key| {
                            world.has_component(handle, key)
                        })
                        .map_err(|error| error.failed(at))?;
                }
            }
        }
        if call.world.system_id().0 == 0 && invocation.signature.checks_entity_overlap() {
            let mut validation = Ok(());
            call.candidate.derived.hierarchy_rows.visit(
                &call.candidate.entities,
                3,
                |range, _, hidden| {
                    for &(entity, handle) in range {
                        if validation.is_err() {
                            break;
                        }
                        validation = invocation.signature.validate_entity(
                            invocation.name,
                            entity,
                            hidden,
                            |key| world.has_component(handle, key),
                        );
                    }
                },
            );
            validation.map_err(|error| error.failed(at))?;
        }
        let tick = Tick {
            number: TickNumber(call.candidate.state.tick_number(call.tick)),
            rate: self.rate(),
            scene_entered: TickNumber(call.candidate.state.stage.scene_entered),
            phase_time: call.candidate.state.stage.phase_clock.time(self.rate()),
        };
        let entities = Arc::clone(&call.candidate.entities);
        let mut scratch = call.candidate.execution.take_changes();
        scratch.reset();
        let run = if invocation.signature.random_parameter().is_none() {
            0
        } else if call.controlling {
            call.player.expect("control player").0.control_stream()
        } else if call.world.system_id().0 != 0 {
            call.candidate.state.count_random_run(invocation.name)
        } else {
            0
        };
        let parts = ReadContextParts {
            entities: &entities,
            executor: call.executor,
            tick,
            seed: call.candidate.state.random.seed,
            stream: invocation.stream,
            run,
            stage,
            names: self.shared_names(),
            player: call.player,
            read_answers: call.read_answers(),
        };
        let mut context = Context {
            world: Some(call.world),
            #[cfg(feature = "multiplayer")]
            controller: None,
            #[cfg(feature = "multiplayer")]
            controller_resources: None,
            bindings: &call.slot.bindings,
            candidate: call.candidate,
            columns: &self.columns,
            changes: &mut scratch,
            name: invocation.name,
        };
        let result = fault::invoke(
            #[cfg(feature = "dev")]
            &context.candidate.execution.diagnostics(),
            at,
            || invocation.call(&mut context, &parts),
        );
        scratch.release_directory();
        let result = (|| match result {
            Ok(output) => {
                if !call.candidate.player_edits.is_empty() {
                    let edited =
                        self.apply_player_edits(call, &entities, &mut scratch, invocation.name);
                    scratch.release_directory();
                    edited?;
                }
                if call
                    .candidate
                    .requests
                    .lock()
                    .expect("requests")
                    .error
                    .is_none()
                    && !call.candidate.glyphs.is_empty()
                {
                    // A refused or panicking callback must still return the
                    // directory, or the next tick cannot take it back.
                    let placed = self.place_glyphs(call, &entities, &mut scratch, &parts);
                    scratch.release_directory();
                    placed.map_err(|error| error.failed(at))?;
                }
                if let Some(error) = call
                    .candidate
                    .requests
                    .lock()
                    .expect("requests")
                    .error
                    .take()
                {
                    return Err(error.failed(at));
                }
                if let Some(permit) = &call.slot.permit {
                    scratch.submit(
                        &call.world.read(),
                        &call.slot.bindings,
                        permit,
                        call.candidate,
                        call.edits,
                    );
                }
                self.check_family_changes(call)?;
                Ok(output)
            }
            Err(error) => Err(error.failed(at)),
        })();
        scratch.return_prefab_buffers();
        call.candidate.execution.return_changes(scratch);
        result
    }

    fn place_glyphs(
        &self,
        call: &mut Call<'_, '_, '_>,
        entities: &crate::runtime::LiveDirectory,
        changes: &mut Changes,
        parts: &ReadContextParts<'_>,
    ) -> Result {
        let tick = call.tick;
        let candidate = &mut *call.candidate;
        let glyphs = std::mem::take(&mut candidate.glyphs);
        let tiles = &self.plans()[candidate.state.stage.scene].tiles;
        candidate
            .derived
            .hierarchy_rows
            .prepare(entities, &candidate.state.hierarchy.tree);
        changes.prepare_player_edits(candidate, entities, call.world.read().capacity());
        let mut context = Context {
            world: Some(call.world),
            #[cfg(feature = "multiplayer")]
            controller: None,
            #[cfg(feature = "multiplayer")]
            controller_resources: None,
            bindings: &call.slot.bindings,
            candidate,
            columns: &self.columns,
            changes,
            name: "tile glyph spawn",
        };
        let replaced = std::mem::take(&mut context.candidate.replaced_glyphs);
        for (placed, order) in glyphs {
            context.changes.skip_glyphs.clear();
            for (_, names) in replaced.iter().filter(|(at, _)| order < *at) {
                context.changes.skip_glyphs.extend(names);
            }
            let callback = tiles.callback(placed.glyph);
            #[cfg(feature = "dev")]
            {
                context.changes.glyph = callback.made;
            }
            let function = &callback.invoke;
            context.candidate.placed = Some(placed);
            let run = if function.signature.random_parameter().is_some() {
                context.candidate.state.count_random_run(function.name)
            } else {
                0
            };
            let parts = ReadContextParts {
                stream: function.stream,
                run,
                player: None,
                read_answers: match parts.read_answers {
                    crate::input::offer::ReadAnswers::All => crate::input::offer::ReadAnswers::All,
                    _ => crate::input::offer::ReadAnswers::None,
                },
                ..*parts
            };
            let at = At::rule(function.name, tick);
            let result = fault::invoke(
                #[cfg(feature = "dev")]
                &context.candidate.execution.diagnostics(),
                at,
                || function.call(&mut context, &parts),
            );
            context.candidate.placed = None;
            result.map_err(|error| {
                let mut error = error.failed(at);
                if let Error::Refused(told) = &mut error {
                    let (glyph, cell) = (placed.glyph, placed.cell);
                    told.object = format!("glyph {glyph:?} at {cell:?}");
                }
                error
            })?;
        }
        context.changes.skip_glyphs.clear();
        context.changes.release_directory();
        Changes::finish_player_edits(&mut context)
    }

    fn apply_player_edits(
        &self,
        call: &mut Call<'_, '_, '_>,
        entities: &crate::runtime::LiveDirectory,
        changes: &mut Changes,
        name: &str,
    ) -> Result {
        use crate::player::PlayerEdit;

        let world = call.world.read();
        changes.prepare_player_edits(call.candidate, entities, world.capacity());
        let candidate = &mut *call.candidate;
        let state = &mut candidate.state;
        for edit in candidate.player_edits.drain(..) {
            match edit {
                PlayerEdit::Roster(command) => {
                    use crate::player::RosterChange;
                    let departing = match command {
                        RosterChange::Join { seat, .. } => state
                            .players
                            .roster
                            .occupant(seat)
                            .map(|entry| entry.player),
                        RosterChange::Leave(player) => Some(player),
                        RosterChange::Away(_) | RosterChange::Back(_) => None,
                    };
                    if let Some(player) = departing {
                        state.offers.player_left(player);
                    }
                    // A hold ends without its screen when its player leaves, is
                    // away or is replaced by a bot.
                    if let (Some(player), Some(pause)) = (
                        departing.or(match command {
                            RosterChange::Away(player) => Some(player),
                            _ => None,
                        }),
                        state.pause.as_mut(),
                    ) {
                        pause.release(player);
                    }
                    let tick_number = state.tick_number(call.tick);
                    let waiting_joins = state
                        .pause
                        .as_mut()
                        .filter(|pause| pause.waits())
                        .map(|pause| &mut pause.waiting_joins);
                    if let Some(entity) = command.apply(
                        &mut state.players.roster,
                        &mut candidate.events,
                        TickNumber(tick_number),
                        state.players.away,
                        waiting_joins,
                    ) {
                        changes.retire(entity);
                    }
                    state.resources.update_players(&state.players.roster, false);
                    state.players.input.synchronize(&state.players.roster);
                }
                PlayerEdit::Respawn(player) => {
                    if let Some(occupant) = state.players.roster.get_mut(player) {
                        occupant.spawn_pending = true;
                    }
                }
                PlayerEdit::Possess(player, entity) => {
                    let Some(handle) = world.handle(entity.stable()) else {
                        continue;
                    };
                    let Some(occupant) = state.players.roster.get_mut(player) else {
                        continue;
                    };
                    for (phase, function, signature) in &self.plans()[state.stage.scene].controls {
                        if phase.is_none() || *phase == state.stage.phase {
                            signature
                                .validate_character(
                                    function,
                                    player,
                                    entity,
                                    state.hierarchy.tree.is_disabled(entity),
                                    |key| world.has_component(handle, key),
                                )
                                .map_err(|error| error.failed(At::rule(function, call.tick)))?;
                        }
                    }
                    if let Some(old) = occupant.character.replace(entity) {
                        changes.set_player(old, None);
                    }
                    occupant.spawn_pending = false;
                    changes.set_player(entity, Some(player));
                }
            }
        }
        let mut context = Context {
            world: Some(call.world),
            #[cfg(feature = "multiplayer")]
            controller: None,
            #[cfg(feature = "multiplayer")]
            controller_resources: None,
            bindings: &call.slot.bindings,
            candidate: call.candidate,
            columns: &self.columns,
            changes,
            name,
        };
        Changes::finish_player_edits(&mut context)
    }

    fn rule(
        &self,
        rule: &Rule,
        stage: Landing,
        elapsed: u64,
        call: &mut Call<'_, '_, '_>,
    ) -> Result {
        let clock = &call.candidate.state.stage;
        if let Some(reason) = rule.skipped_for(
            self.names().phase_at(clock.scene, clock.phase),
            elapsed,
            self.rate(),
        ) {
            #[cfg(not(feature = "dev"))]
            let _ = reason;
            #[cfg(feature = "dev")]
            if let Some(trace) = &mut call.candidate.trace {
                trace.skip(reason);
            }
            return Ok(());
        }
        call.candidate.heard_a_hand();
        let mut answers = false;
        for condition in &rule.conditions {
            // Conditions shared by a group have one decision, even if an earlier rule
            // changes a resource that decision read.
            let key = Arc::as_ptr(condition).addr();
            let (holds, heard) = if let Some(value) = call.candidate.execution.saved(key) {
                value
            } else {
                let holds = self.invoke(&condition.invocation, stage, call)?;
                let decision = (holds, call.candidate.heard_a_hand());
                call.candidate.execution.remember(key, decision);
                decision
            };
            answers |= heard;
            if !holds {
                #[cfg(feature = "dev")]
                if let Some(trace) = &mut call.candidate.trace {
                    trace.skip("condition_false");
                }
                return Ok(());
            }
        }
        #[cfg(feature = "dev")]
        if let Some(trace) = &mut call.candidate.trace {
            trace.ran(call.player.map(|(p, _)| p.seat()));
        }
        if answers {
            call.candidate.hear_a_hand();
        }
        call.marked_reader = rule.even_when_paused;
        #[cfg(feature = "dev")]
        let start = call.profile.map(crate::dev::Profile::clock);
        #[cfg(feature = "dev")]
        let born = call.candidate.spawned_entities.len();
        let result = self.invoke(&rule.invoke, stage, call);
        call.candidate.heard_a_hand();
        #[cfg(feature = "dev")]
        if let (Some(profile), Some(start)) = (call.profile, start) {
            let born = call.candidate.spawned_entities.len().saturating_sub(born);
            profile.record(call.world.system_id().0 as usize, start, born);
        }
        result
    }

    fn install(&self, authority: &Authority, call: &mut Call<'_, '_, '_>) -> Result {
        let candidate = &mut *call.candidate;
        match candidate.transition.as_ref() {
            Some(Transition::Scene(index, value)) => {
                crate::data::value::check_value(value.as_ref())?;
                candidate.outgoing_events.extend(candidate.events.lengths());
                if matches!(candidate.state.held, Some(Transition::Phase(_))) {
                    candidate.state.held = None;
                }
                if !matches!(authority.operation, Operation::Start(..)) {
                    despawn_all(
                        call.slot
                            .permit
                            .as_ref()
                            .expect("scene can retire entities"),
                        call.edits,
                        &call.world.read(),
                        &mut candidate.staged_world_edits,
                    );
                }
                candidate.state.hierarchy.tree =
                    Arc::new(candidate.state.hierarchy.tree.next_scene());
                Arc::get_mut(&mut candidate.entities)
                    .expect("directory loans ended")
                    .clear();
                candidate.entities_valid = true;
                candidate.entities_at = None;
                candidate.derived.hierarchy_rows.invalidate();
                candidate.state.stage.scene = *index;
                candidate.state.offers.leave();
                candidate.deal_names.clone_from(self.deals(*index));
                candidate.state.environment.space_cell = self.plans()[*index].space_cell;
                if candidate.state.environment.level.used() {
                    candidate
                        .derived
                        .level_cache
                        .retain_tick(call.tick, &candidate.state.environment.level_built.0);
                    Arc::make_mut(&mut candidate.state.environment.level).leave();
                    candidate.state.environment.level_built = crate::level::Derived::default();
                }
                #[cfg(not(thrum_flat))]
                {
                    let (space3d, floor) = self.space3d(*index);
                    let environment = &mut candidate.state.environment;
                    environment.space3d = space3d;
                    candidate.derived.level3d_cache.enter(
                        call.tick,
                        &mut environment.level3d,
                        floor,
                    )?;
                }
                let (tiles, limit) = self.level(*index);
                candidate.tiles.clone_from(tiles);
                candidate.level_limit = limit;
                candidate.state.players.away = self.plans()[*index].away;
                candidate.state.players.entry_characters.clear();
                candidate.state.stage.scene_value = Some(SceneValue(Arc::clone(value)));
                candidate.state.stage.scene_entry = candidate
                    .state
                    .stage
                    .scene_entry
                    .checked_add(1)
                    .expect("scene identity exhausted");
                if candidate.state.entry_counts.is_some() {
                    candidate.state.entry_counts =
                        Some(crate::runtime::EntryCounts::at_entry(&candidate.state));
                }
                candidate.state.stage.scene_entered = candidate.state.tick_number(call.tick);
                if let Some(pause) = &mut candidate.state.pause {
                    pause.by = None;
                    pause.holds.clear();
                    pause.still = 0;
                    pause.stood = false;
                }
                // A blow in the scene that is left does not hold this one.
                candidate.requests.lock().expect("requests").still = 0;
                candidate.state.resources.remove_scene();
                for resource in &self.plans()[*index].resources {
                    candidate.state.resources.install(resource.as_ref(), true);
                }
                let state = &mut candidate.state;
                crate::weather::enter(
                    &mut state.resources,
                    &mut state.environment.air,
                    self.rate(),
                    candidate.restored.is_some(),
                );
                for player in crate::Players(&state.players.roster).iter() {
                    let entry = state
                        .players
                        .roster
                        .get_mut(player)
                        .expect("current player");
                    entry.character = None;
                    entry.spawn_pending = true;
                }
                state.resources.update_players(&state.players.roster, false);
                set_phase(candidate, None);
            }
            Some(Transition::Phase(phase)) => {
                candidate
                    .state
                    .offers
                    .end_phase(&mut candidate.offer_notices);
                set_phase(candidate, Some(*phase));
            }
            None => {}
        }
        Ok(())
    }

    #[cfg(feature = "dev")]
    fn admit_dev_edit(
        &self,
        call: &mut Call<'_, '_, '_>,
        edit: &crate::runtime::WorldEdit,
    ) -> Result {
        use crate::runtime::WorldEdit;

        // A later refusal discards this provisional spelling with the candidate.
        for name in edit.layer_names() {
            call.candidate.layers.keep(name);
        }
        if let WorldEdit::Resource(value, _) = edit {
            let state = &mut call.candidate.state;
            state.resources.update(value.as_ref())?;
            crate::weather::enter(
                &mut state.resources,
                &mut state.environment.air,
                self.rate(),
                false,
            );
            return Ok(());
        }
        let world = call.world.read();
        call.candidate.list_entities(&world);
        let entities = Arc::clone(&call.candidate.entities);
        let mut changes = call.candidate.execution.take_changes();
        changes.reset();
        changes.prepare_player_edits(call.candidate, &entities, world.capacity());
        let result = (|| {
            match edit {
                WorldEdit::Component(entity, value, _) => changes.dev_set(*entity, value.as_ref()),
                WorldEdit::Spawn(prefab) => changes.dev_spawn(prefab)?,
                WorldEdit::Despawn(entity) => {
                    if !changes.retire(*entity) {
                        return Err(Error::invalid("dev edit", "entity is no longer alive"));
                    }
                }
                WorldEdit::Resource(_, _) => unreachable!("resource edits are not structural"),
            }
            changes.finish_dev(call.candidate, &world, &call.slot.bindings, &self.columns)
        })();
        changes.release_directory();
        if result.is_ok() {
            changes.submit(
                &world,
                &call.slot.bindings,
                call.slot.permit.as_ref().expect("admission structure"),
                call.candidate,
                call.edits,
            );
        }
        changes.return_prefab_buffers();
        call.candidate.execution.return_changes(changes);
        result
    }

    fn admit_restore(&self, authority: &Authority, call: &mut Call<'_, '_, '_>) -> Result {
        if authority.inputs.cancel_restore {
            call.candidate.state.restoring = None;
        }
        if let Some(piece) = &authority.inputs.restore {
            let decoder = self
                .save_decoders
                .iter()
                .find(|decoder| crate::names::presented(decoder.name) == piece.name)
                .ok_or_else(|| {
                    Error::invalid(&piece.name, "save type has no registered capture")
                })?;
            let payload = crate::run::assembly::Assembly::admit(
                &mut call.candidate.state.restoring,
                piece,
                *decoder,
            )?;
            if let Some(payload) = payload {
                if authority.inputs.scene.is_none() {
                    return Err(Error::invalid(
                        &piece.slot,
                        "restore has no destination scene",
                    ));
                }
                let state = &call.candidate.state;
                let number = if state.rules_wait_next() {
                    state.tick_number(call.tick)
                } else if let Some(pause) = &state.pause {
                    pause.game_tick.saturating_add(1)
                } else {
                    call.tick
                };
                let tick = Tick {
                    number: TickNumber(number),
                    rate: self.rate(),
                    scene_entered: TickNumber(number),
                    phase_time: crate::Seconds::ZERO,
                };
                call.candidate.restored = Some((decoder.read)(
                    &payload,
                    &self.content,
                    &self.prefabs,
                    tick,
                )?);
            } else if authority.inputs.scene.is_some() {
                return Err(Error::invalid(
                    &piece.slot,
                    "scene requested before the complete save",
                ));
            }
        }
        Ok(())
    }

    fn admit_tick_roster(
        &self,
        authority: &Authority,
        call: &mut Call<'_, '_, '_>,
        paused: bool,
        landed: &[(usize, Vec<u8>)],
    ) -> Result {
        let state = &mut call.candidate.state;
        state.resources.update_players(&state.players.roster, true);
        if !paused {
            call.candidate.carried_arrivals = state.players.entry_characters.len();
            call.candidate
                .events
                .extend(state.players.entry_characters.drain(..));
            if std::mem::take(&mut state.players.roster.announce_first) {
                call.candidate
                    .events
                    .extend(std::iter::once(crate::PlayerJoined {
                        player: crate::Player::FIRST,
                    }));
            }
        }
        if !authority.inputs.roster.is_empty() || !landed.is_empty() {
            call.candidate.player_edits.extend(
                authority
                    .inputs
                    .roster
                    .iter()
                    .copied()
                    .map(crate::player::PlayerEdit::Roster),
            );
            call.candidate
                .player_edits
                .extend(landed.iter().map(|(seat, _)| {
                    crate::player::PlayerEdit::Roster(crate::player::RosterChange::Join {
                        seat: *seat,
                        bot: false,
                    })
                }));
            let entities = Arc::clone(&call.candidate.entities);
            let mut scratch = call.candidate.execution.take_changes();
            scratch.reset();
            let result = self.apply_player_edits(call, &entities, &mut scratch, "admit the roster");
            scratch.release_directory();
            if result.is_ok() {
                scratch.submit(
                    &call.world.read(),
                    &call.slot.bindings,
                    call.slot.permit.as_ref().expect("roster structure"),
                    call.candidate,
                    call.edits,
                );
            }
            scratch.return_prefab_buffers();
            call.candidate.execution.return_changes(scratch);
            result?;
        }
        #[cfg(feature = "multiplayer")]
        for (seat, bytes) in landed {
            let state = &mut call.candidate.state;
            if let Some(player) = state
                .players
                .roster
                .occupant(*seat)
                .map(|entry| entry.player)
            {
                crate::run::restore::apply_profile(
                    &self.profiles,
                    state,
                    player,
                    bytes,
                    &self.content,
                );
            }
        }
        Ok(())
    }

    fn start_tick(&self, authority: &Authority, call: &mut Call<'_, '_, '_>) -> Result {
        self.admit_restore(authority, call)?;
        #[cfg(feature = "multiplayer")]
        let landed = call
            .candidate
            .state
            .resources
            .get_mut::<crate::definition::profile::Intake>()
            .filter(|_| !authority.inputs.profile.is_empty())
            .map_or_else(Vec::new, |intake| {
                intake.complete(&authority.inputs.profile, &self.profiles)
            });
        #[cfg(not(feature = "multiplayer"))]
        let landed = [];
        let has_roster_edits = !authority.inputs.roster.is_empty() || !landed.is_empty();
        #[cfg(feature = "multiplayer")]
        let continued = if authority.inputs.lobby_continue {
            let restored =
                crate::run::restore::read_checkpoint(authority, call.candidate, call.tick)?;
            let scene = self
                .continue_scene
                .as_ref()
                .map(|selector| selector.pick(&restored))
                .transpose()?;
            call.candidate.restored = Some(restored);
            scene
        } else {
            None
        };
        #[cfg(not(feature = "multiplayer"))]
        let continued: Option<crate::data::value::ValueRef> = None;
        if let Some(request) = continued.as_ref().or(authority.inputs.scene.as_ref()) {
            let from = &self.plans()[call.candidate.state.stage.scene];
            if !from.accepts.contains(&request.id()) {
                return Err(Error::refused(
                    "T0305",
                    from.label,
                    format!(
                        "the screen requested {}, which this scene does not accept",
                        request.label()
                    ),
                    "Add scene.accepts::<Target>() to this scene's description, using the requested type.",
                ));
            }
            let target = self
                .names()
                .0
                .iter()
                .position(|known| known.id == request.id())
                .ok_or_else(|| {
                    Error::refused(
                        "T0305",
                        request.label(),
                        "the requested scene was never registered",
                        "Add its description with Game::scene(..).",
                    )
                })?;
            let mut requests = call.candidate.requests.lock().expect("requests");
            if requests.next.is_none() || call.candidate.restored.is_some() {
                requests.next = Some(Transition::Scene(target, Arc::clone(request)));
            }
        }
        #[cfg(feature = "dev")]
        if let Some(edit) = &authority.inputs.edit {
            self.admit_dev_edit(call, edit)?;
        }
        let state = &mut call.candidate.state;
        if !authority.inputs.pause.is_empty() {
            let pause = state
                .pause
                .get_or_insert_with(|| crate::runtime::PauseState {
                    game_tick: call.tick.saturating_sub(1),
                    ..crate::runtime::PauseState::default()
                });
            for request in &authority.inputs.pause {
                pause.apply(*request);
            }
        }
        for setting in &authority.inputs.settings {
            state.resources.update(setting.as_ref())?;
        }
        #[cfg(feature = "dev")]
        if authority.inputs.time_step
            && let Some(pause) = &mut state.pause
        {
            call.candidate.stepped_pause =
                Some((pause.by.take(), std::mem::take(&mut pause.holds)));
        }
        if !state.paused()
            && let Some(pause) = &mut state.pause
        {
            pause.begin_tick();
        }
        // A tick that stands still for a blow admits what a paused one does.
        let paused = state.rules_wait();
        call.candidate.admission_paused = Some(paused);
        state.commands.extend(
            authority
                .inputs
                .commands
                .iter()
                .filter(|message| state.players.roster.get(message.player()).is_some())
                .cloned(),
        );
        if paused
            && !has_roster_edits
            && authority.inputs.pause.is_empty()
            && authority.inputs.commands.is_empty()
            && authority.inputs.scene.is_none()
            && authority.inputs.replies.is_empty()
            && !authority.inputs.admits_settings_or_edit()
        {
            return Ok(());
        }
        if !paused && let Some(pause) = &mut state.pause {
            pause.game_tick = pause.game_tick.saturating_add(1);
            call.candidate.events.extend(
                pause
                    .waiting_joins
                    .drain(..)
                    .map(|player| crate::PlayerJoined { player }),
            );
        }
        let space3d = call.candidate.state.environment.space3d;
        if has_roster_edits || space3d || call.candidate.state.environment.space_cell.is_some() {
            let world = call.world.read();
            if has_roster_edits {
                call.candidate.list_entities(&world);
            }
            if call.candidate.state.environment.space_cell.is_some() {
                call.candidate
                    .derived
                    .space
                    .get_mut()
                    .expect("tick start space")
                    .begin(
                        call.slot
                            .bindings
                            .spatial2d(&world, &call.candidate.state.hierarchy.tree),
                        call.candidate
                            .state
                            .environment
                            .space_cell
                            .unwrap_or_default(),
                        call.candidate.state.environment.level_built.0.collision(),
                    );
            }
            #[cfg(not(thrum_flat))]
            if space3d {
                let candidate = &mut *call.candidate;
                candidate
                    .derived
                    .space3d
                    .get_mut()
                    .expect("tick start space")
                    .begin(
                        call.slot
                            .bindings
                            .spatial3d(&world, &candidate.state.hierarchy.tree),
                        candidate.state.environment.level3d.collision(),
                    );
            }
        }
        self.admit_tick_roster(authority, call, paused, &landed)?;
        let state = &mut call.candidate.state;
        let number = TickNumber(state.tick_number(call.tick));
        state.offers.synchronize(
            crate::Players(&state.players.roster),
            number,
            &mut call.candidate.offer_notices,
        );
        state.offers.admit(&authority.inputs.replies);
        if paused {
            return Ok(());
        }
        let state = &mut call.candidate.state;
        state.players.input.synchronize(&state.players.roster);
        for player in crate::Players(&state.players.roster).iter() {
            let status = crate::Players(&state.players.roster).status(player);
            let is_bot = state.players.away.is_bot(status);
            let frame = if status == crate::PlayerStatus::Here {
                &authority.inputs.frames[player.seat()]
            } else {
                &crate::input::frame::OfferedFrame::Neutral
            };
            state.players.input.admit(player, frame, is_bot);
        }
        for (_, count) in &mut state.random.random_runs {
            *count = 0;
        }
        if state.stage.phase.is_some() {
            state.stage.phase_clock.advance();
        }
        if let Some(air) = crate::weather::step(&mut state.resources) {
            state.environment.air = Some(air);
        }
        Ok(())
    }

    fn deal(
        &self,
        invocation: &Invocation<Vec<crate::data::value::ValueRef>>,
        call: &mut Call<'_, '_, '_>,
    ) -> Result {
        for asked in call.candidate.state.offers.missing(invocation.name) {
            call.candidate.asked = Some(asked);
            let cards = self.invoke(invocation, Landing::Rules, call)?;
            call.candidate.asked = None;
            call.candidate.state.offers.put_hand(asked, cards)?;
        }
        Ok(())
    }

    fn finish_rules(&self, call: &mut Call<'_, '_, '_>) -> Result {
        let candidate = &mut *call.candidate;
        if candidate.admission_paused == Some(false) {
            candidate.state.commands.clear();
        }
        candidate
            .state
            .offers
            .finish_rules(candidate.admission_paused, &mut candidate.offer_notices);
        if !candidate.state.paused() {
            // An answer that waits a moment for a blow needs no word to the maker.
            candidate
                .offer_notices
                .retain(|notice| !matches!(notice, crate::input::offer::OfferNotice::Waiting(_)));
        }
        if call.candidate.transition.is_some() {
            self.validate_roster_controls(call)?;
        }
        let (held, still) = {
            let mut requests = call.candidate.requests.lock().expect("requests");
            (requests.next.take(), std::mem::take(&mut requests.still))
        };
        call.candidate.state.stand_still(still, call.tick);
        if call.candidate.state.held.is_none() {
            call.candidate.state.held = held;
        }
        Ok(())
    }

    fn run_step(&self, authority: &Authority, step: &Step, call: &mut Call<'_, '_, '_>) -> Result {
        #[cfg(feature = "dev")]
        {
            let level = match &authority.operation {
                Operation::Level(built) => Some(Arc::clone(built)),
                _ => None,
            };
            if let Some(built) = level {
                return self.build_level(&built, step, call);
            }
        }
        self.execute(authority, step, call)
    }

    /// Build the scene's level alone, as entering the scene in the world that stands would, and
    /// then end the operation so that nothing is kept.
    #[cfg(feature = "dev")]
    fn build_level(
        &self,
        built: &std::sync::Mutex<Option<crate::level3d::Recipe>>,
        step: &Step,
        call: &mut Call<'_, '_, '_>,
    ) -> Result {
        match step {
            Step::Manual => call.candidate.state.environment.level3d.clear(),
            Step::EnterScene(when, rule) if *when == call.candidate.state.stage.scene => {
                self.rule(rule, Landing::EnteringScene, 0, call)
            }
            Step::SelectPhase => {
                let level = (*call.candidate.state.environment.level3d.recipe).clone();
                *built.lock().expect("built level") = Some(level);
                Err(Error::invalid("level", "it was built to be compared"))
            }
            _ => Ok(()),
        }
    }

    fn admit(&self, authority: &Authority, call: &mut Call<'_, '_, '_>) -> Result {
        match &authority.operation {
            Operation::Tick => self.start_tick(authority, call),
            #[cfg(feature = "dev")]
            Operation::Edit(edit) => self.admit_dev_edit(call, edit),
            Operation::Manual(invocation) => self.invoke(invocation, Landing::Rules, call),
            _ => Ok(()),
        }
    }

    fn execute(&self, authority: &Authority, step: &Step, call: &mut Call<'_, '_, '_>) -> Result {
        let scene = call.candidate.state.stage.scene;
        let phase = call.candidate.state.stage.phase;
        let paused = call.candidate.state.rules_wait();
        // A rule for a pause does not run while the world stands still for a blow.
        let paused_rules = call.candidate.state.paused();
        let paused_admits = authority.inputs.admits_in_a_pause();
        match step {
            Step::Manual => self.admit(authority, call)?,
            Step::Main(when_scene, when_phase, rule)
                if *when_scene == scene && (when_phase.is_none() || *when_phase == phase) =>
            {
                if matches!(authority.operation, Operation::Tick)
                    && (!paused
                        || (!rule.control
                            && rule.even_when_paused
                            && paused_rules
                            && paused_admits))
                {
                    let elapsed = if rule.cadence.is_none() {
                        0
                    } else if when_phase.is_some() {
                        call.candidate.state.stage.phase_clock.elapsed
                    } else {
                        call.candidate
                            .state
                            .tick_number(call.tick)
                            .saturating_sub(call.candidate.state.stage.scene_entered)
                    };
                    if rule.control {
                        call.controlling = true;
                        for player in crate::Players(&call.candidate.state.players.roster).iter() {
                            if let Some(character) =
                                crate::Players(&call.candidate.state.players.roster)
                                    .character(player)
                            {
                                call.player = Some((player, Some(character)));
                                let system = call.world.system_id().0 as usize;
                                call.candidate.made_by(system, Some(player));
                                #[cfg(feature = "multiplayer")]
                                let before =
                                    call.candidate.control_emissions.as_ref().map(|_| {
                                        call.candidate.events.lengths().collect::<Vec<_>>()
                                    });
                                self.rule(rule, Landing::Rules, elapsed, call)?;
                                #[cfg(feature = "multiplayer")]
                                if let Some((before, ranges)) = before
                                    .as_ref()
                                    .zip(call.candidate.control_emissions.as_mut())
                                {
                                    crate::runtime::EmissionRange::record(
                                        ranges,
                                        player,
                                        call.world.system_id().0 as usize,
                                        before,
                                        &call.candidate.events,
                                    );
                                }
                            }
                        }
                        call.player = None;
                        call.controlling = false;
                    } else {
                        self.rule(rule, Landing::Rules, elapsed, call)?;
                    }
                }
            }
            Step::Spawn(when_scene, seat, at, spawn) if *when_scene == scene => {
                if let Some(stage) = Self::spawn_stage(authority, call.candidate, *at)
                    && let Some(occupant) = call.candidate.state.players.roster.occupant(*seat)
                    && occupant.spawn_pending
                    && !(call.candidate.state.players.away == crate::Away::Remove
                        && matches!(occupant.status, crate::PlayerStatus::Away { .. }))
                {
                    call.player = Some((occupant.player, occupant.character));
                    self.invoke(&spawn.invoke, stage, call)?;
                    call.player = None;
                }
            }
            Step::Expire(when_scene, when_phase, next)
                if *when_scene == scene && Some(*when_phase) == phase =>
            {
                if matches!(authority.operation, Operation::Tick)
                    && !paused
                    && call.candidate.state.stage.phase_clock.remaining == Some(0)
                {
                    let mut requests = call.candidate.requests.lock().expect("requests");
                    if requests.next.is_none()
                        && let Some(next) = next
                    {
                        requests.next = Some(Transition::Phase(*next));
                    }
                }
            }
            Step::ExpiryRule(when_scene, when_phase, rule)
                if *when_scene == scene && Some(*when_phase) == phase =>
            {
                if matches!(authority.operation, Operation::Tick)
                    && !paused
                    && call.candidate.state.stage.phase_clock.remaining == Some(0)
                {
                    self.rule(
                        rule,
                        Landing::Rules,
                        call.candidate.state.stage.phase_clock.elapsed,
                        call,
                    )?;
                }
            }
            Step::Choose => {
                let mut requests = call.candidate.requests.lock().expect("requests");
                let operation = &authority.operation;
                call.candidate.transition = match operation {
                    Operation::Start(index, value) => {
                        Some(Transition::Scene(*index, Arc::clone(value)))
                    }
                    Operation::Transition(transition) => Some(transition.clone()),
                    Operation::Tick if paused && !paused_admits => None,
                    Operation::Tick | Operation::Manual(_) => requests.next.take(),
                    #[cfg(feature = "dev")]
                    Operation::Level(_) | Operation::Edit(_) => None,
                };
                if matches!(operation, Operation::Tick)
                    && !paused
                    && call.candidate.state.stage.phase_clock.remaining == Some(0)
                {
                    call.candidate.state.stage.phase_clock.remaining = None;
                }
            }
            Step::Exit(when_scene, when_phase, rule) if *when_scene == scene => {
                if let Some(stage) = Self::exit_stage(authority, call.candidate, *when_phase) {
                    self.rule(rule, stage, 0, call)?;
                }
            }
            Step::Install => self.install(authority, call)?,
            Step::EnterScene(when, rule)
                if *when == scene
                    && matches!(call.candidate.transition, Some(Transition::Scene(..))) =>
            {
                self.rule(rule, Landing::EnteringScene, 0, call)?;
            }
            Step::SelectPhase
                if matches!(call.candidate.transition, Some(Transition::Scene(..))) =>
            {
                let resume = call
                    .candidate
                    .requests
                    .lock()
                    .expect("requests")
                    .resume
                    .take();
                if let Some((phase, clock)) = resume {
                    set_phase(call.candidate, Some(phase));
                    call.candidate.resumed = true;
                    call.candidate.state.stage.phase_clock = clock.ticks(self.rate());
                } else {
                    set_phase(call.candidate, self.plans()[scene].first_phase);
                }
            }
            Step::EnterPhase(when_scene, when_phase, rule)
                if Self::entering(call.candidate, *when_scene, *when_phase) =>
            {
                self.rule(rule, Landing::EnteringPhase, 0, call)?;
            }
            Step::Length(when_scene, when_phase, length)
                if Self::entering(call.candidate, *when_scene, *when_phase) =>
            {
                let time = match length {
                    Duration::Fixed(seconds) => *seconds,
                    Duration::Read(read) => self.invoke(read, Landing::EnteringPhase, call)?,
                };
                call.candidate.state.stage.phase_clock.remaining =
                    Some(time.ticks(self.rate()).max(1));
            }
            Step::Deal(when_scene, deal) if *when_scene == scene => {
                self.deal(deal.callback(), call)?;
            }
            Step::FinishRules => {
                self.finish_rules(call)?;
                #[cfg(feature = "dev")]
                if authority.inputs.time_step {
                    call.candidate.restore_stepped_pause();
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn spawn_stage(authority: &Authority, candidate: &Candidate, at: SpawnAt) -> Option<Landing> {
        match at {
            SpawnAt::AfterAdmission => {
                let operation = &authority.operation;
                let active = match operation {
                    Operation::Tick => !candidate.state.rules_wait(),
                    Operation::Manual(rule) => rule.signature.mutates_roster(),
                    _ => false,
                };
                active.then_some(Landing::Rules)
            }
            SpawnAt::Tick | SpawnAt::Expiry(_) => {
                let active = match at {
                    SpawnAt::Expiry(phase) => {
                        candidate.state.stage.phase == Some(phase)
                            && candidate.state.stage.phase_clock.remaining == Some(0)
                    }
                    _ => true,
                };
                (active
                    && !candidate.state.rules_wait()
                    && matches!(authority.operation, Operation::Tick))
                .then_some(Landing::Rules)
            }
            SpawnAt::Exit(phase) => Self::exit_stage(authority, candidate, phase),
            SpawnAt::SceneEntry => matches!(candidate.transition, Some(Transition::Scene(..)))
                .then_some(Landing::EnteringScene),
            SpawnAt::PhaseEntry(phase) => {
                Self::entering(candidate, candidate.state.stage.scene, phase)
                    .then_some(Landing::EnteringPhase)
            }
        }
    }

    fn exit_stage(
        authority: &Authority,
        candidate: &Candidate,
        phase: Option<usize>,
    ) -> Option<Landing> {
        if matches!(authority.operation, Operation::Start(..)) {
            return None;
        }
        match &candidate.transition {
            Some(Transition::Scene(..))
                if phase.is_none() || phase == candidate.state.stage.phase =>
            {
                Some(Landing::LeavingScene)
            }
            Some(Transition::Phase(_))
                if phase.is_some() && phase == candidate.state.stage.phase =>
            {
                Some(Landing::LeavingPhase)
            }
            _ => None,
        }
    }

    fn entering(candidate: &Candidate, scene: usize, phase: usize) -> bool {
        !candidate.resumed
            && candidate.transition.is_some()
            && candidate.state.stage.scene == scene
            && candidate.state.stage.phase == Some(phase)
    }

    /// Checks query overlap after a rule that changed only the family tree.
    ///
    /// Enabling, disabling or moving an entity changes which queries match it
    /// without staging a world edit, so the runtime's barrier, which checks
    /// `changed_entities` only after world edits, would not run before the
    /// next rule. When a world edit is staged the barrier follows and checks
    /// the same entities against the edited world, so this leaves them to it.
    fn check_family_changes(&self, call: &mut Call<'_, '_, '_>) -> Result {
        let candidate = &mut *call.candidate;
        if candidate.staged_world_edits || candidate.changed_entities.is_empty() {
            return Ok(());
        }
        let result = self.validate_queries(
            &call.world.read(),
            &candidate.state,
            &candidate.changed_entities,
            &candidate.state.hierarchy.tree,
            call.tick,
        );
        candidate.changed_entities.clear();
        result
    }

    pub(crate) fn validate_queries(
        &self,
        world: &WorldRead<'_>,
        state: &AuthorityState,
        changed: &[crate::Entity],
        tree: &crate::entity::family::Tree,
        tick: u64,
    ) -> Result {
        let scene = &self.plans()[state.stage.scene];
        let signatures = &scene.signatures;
        for &entity in changed {
            if let Some(handle) = world.handle(entity.stable()) {
                for &(name, ref signature) in signatures {
                    signature
                        .validate_entity(name, entity, tree.is_disabled(entity), |key| {
                            world.has_component(handle, key)
                        })
                        .map_err(|error| error.failed(At::rule(name, tick)))?;
                }
                if let Some(occupant) = state
                    .players
                    .roster
                    .iter()
                    .find(|seat| seat.character == Some(entity))
                {
                    self.validate_controls(
                        state,
                        occupant.player,
                        entity,
                        tree.is_disabled(entity),
                        |key| world.has_component(handle, key),
                        tick,
                    )?;
                }
            }
        }
        Ok(())
    }

    fn validate_roster_controls(&self, call: &Call<'_, '_, '_>) -> Result {
        let state = &call.candidate.state;
        let world = call.world.read();
        for occupant in state.players.roster.iter() {
            if let Some(entity) = occupant.character
                && let Some(handle) = world.handle(entity.stable())
            {
                self.validate_controls(
                    state,
                    occupant.player,
                    entity,
                    state.hierarchy.tree.is_disabled(entity),
                    |key| world.has_component(handle, key),
                    call.tick,
                )?;
            }
        }
        Ok(())
    }

    fn validate_controls(
        &self,
        state: &AuthorityState,
        player: crate::Player,
        entity: crate::Entity,
        disabled: bool,
        present: impl Fn(ComponentKey) -> bool,
        tick: u64,
    ) -> Result {
        let scene = &self.plans()[state.stage.scene];
        for (phase, name, signature) in &scene.controls {
            if phase.is_none() || *phase == state.stage.phase.or(scene.first_phase) {
                signature
                    .validate_character(name, player, entity, disabled, &present)
                    .map_err(|error| error.failed(At::rule(name, tick)))?;
            }
        }
        Ok(())
    }
}

struct Call<'a, 'w, 'e> {
    slot: &'a BoundSlot,
    world: &'a mut WorldTxn<'w>,
    executor: Executor,
    tick: u64,
    candidate: &'a mut Candidate,
    edits: &'a mut EditWriter<'e, Candidate>,
    marked_reader: bool,
    controlling: bool,
    #[cfg(feature = "dev")]
    profile: Option<&'a crate::dev::Profile>,
    player: Option<(crate::Player, Option<crate::Entity>)>,
}

impl Call<'_, '_, '_> {
    fn read_answers(&self) -> crate::input::offer::ReadAnswers {
        use crate::input::offer::ReadAnswers;
        match self.candidate.admission_paused {
            Some(true) if self.marked_reader => ReadAnswers::AdmittedNow,
            Some(true) => ReadAnswers::None,
            None if self.candidate.state.rules_wait() => ReadAnswers::None,
            Some(false) | None => ReadAnswers::All,
        }
    }
}

pub(crate) fn dispatch(
    authority: &Authority,
    world: &mut WorldTxn<'_>,
    executor: Executor,
    tick: u64,
    candidate: &mut Candidate,
    edits: &mut EditWriter<'_, Candidate>,
) -> Result {
    let index = world.system_id().0 as usize;
    let plan = &authority.program.slots()[index];
    let step = plan.step.as_ref();
    let slot = authority.bound.slot(index);
    candidate.made_by(world.system_id().0 as usize, None);
    #[cfg(feature = "dev")]
    if world.system_id().0 == 0
        && let Some(profile) = authority
            .profile
            .as_ref()
            .filter(|profile| profile.timing())
    {
        profile.begin_tick(candidate.state.stage.scene);
    }
    #[cfg(feature = "dev")]
    if let Some(mut trace) = candidate.trace.take() {
        trace.start(index, plan, &slot.bindings, &world.read(), candidate);
        candidate.trace = Some(trace);
    }
    let mut call = Call {
        slot,
        world,
        executor,
        tick,
        candidate,
        edits,
        marked_reader: false,
        controlling: false,
        player: None,
        #[cfg(feature = "dev")]
        profile: authority
            .profile
            .as_ref()
            .filter(|profile| profile.timing()),
    };
    // A step's admissions can change the family outside a rule's call, so the
    // step ends with the same check before the next rule can run.
    let outcome = authority
        .program
        .run_step(authority, step, &mut call)
        .and_then(|()| authority.program.check_family_changes(&mut call));
    #[cfg(feature = "dev")]
    if let Some(mut trace) = candidate.trace.take() {
        if matches!(*step, Step::Manual) {
            trace.actions = candidate.state.players.input.trace_fields();
        }
        trace.after(&world.read(), candidate, &slot.bindings);
        candidate.trace = Some(trace);
    }
    outcome
}

fn set_phase(candidate: &mut Candidate, phase: Option<usize>) {
    candidate.state.stage.phase = phase;
    candidate.state.stage.phase_clock = PhaseTicks::default();
}

impl Authority {
    pub(crate) fn rule_bindings(&self, id: SystemId) -> &Bindings {
        &self.bound.slot(id.0 as usize).bindings
    }

    pub(crate) fn bindings(&self) -> &Bindings {
        &self.bound.slot(0).bindings
    }
}
