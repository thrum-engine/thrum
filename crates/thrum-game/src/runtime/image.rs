use crate::entity::family::{PoseCuts, Tree};
use crate::{Data, data::DataWriter};
use thrum_core::profile::{Digest, StateDecode, StateDecodeError, StateEncode, StateReader};

use super::{ResourceSlot, Resources};

/// The candidate directory, installed only once all SDK references are sound.
pub(crate) struct ImageInput<'a> {
    authority: &'a super::Authority,
    pub(crate) context: crate::data::ImageContext,
    expected: u64,
    identity: thrum_core::sim::RuleSetIdentity,
    bytes: &'a [u8],
    limit: usize,
}

impl super::Authority {
    pub(crate) fn incoming_image<'a>(
        &'a self,
        identity: thrum_core::sim::RuleSetIdentity,
        expected: u64,
        bytes: &'a [u8],
        limit: usize,
    ) -> ImageInput<'a> {
        ImageInput {
            authority: self,
            expected,
            identity,
            bytes,
            limit,
            context: crate::data::ImageContext {
                content: std::sync::Arc::<crate::content::Catalog>::clone(&self.program.content),
                record_names: std::collections::BTreeMap::new(),
                map_names: std::collections::BTreeMap::new(),
                offer_types: std::collections::BTreeMap::new(),
                issue: std::sync::OnceLock::new(),
            },
        }
    }
}

impl ImageInput<'_> {
    pub(crate) fn restore(
        self,
        runtime: &mut thrum_core::sim::GameRuntime<super::Authority>,
        other_actions: Option<&crate::input::frame::carry::Part>,
        validate: impl FnOnce(
            &super::AuthorityState,
            &crate::data::ImageContext,
        ) -> Result<(), StateDecodeError>,
    ) -> Result<super::AuthorityState, String> {
        let capacity = runtime.read().capacity();
        let authority = self.authority;
        let mut reader = StateReader::new(self.bytes, self.limit).map_err(|why| why.to_string())?;
        let context = std::sync::Arc::new(self.context);
        let catalog = std::sync::Arc::clone(&context);
        reader.give(catalog);
        let installed =
            runtime.restore_world_image_checked(self.identity, reader, |tick, input, directory| {
                if tick != self.expected {
                    return Err(StateDecodeError::Invalid);
                }
                let state = super::AuthorityState::read_image(
                    input,
                    &authority.program,
                    &authority.state,
                    tick,
                    capacity,
                    other_actions,
                )?;
                validate(&state, &context)?;
                state.check_directory(directory).map_err(|why| {
                    context.issue.get_or_init(|| why.to_owned());
                    StateDecodeError::Invalid
                })?;
                Ok(state)
            });
        installed.map_err(|why| {
            context
                .issue
                .get()
                .cloned()
                .unwrap_or_else(|| why.to_string())
        })
    }
}

impl super::AuthorityState {
    fn check_directory(
        &self,
        directory: thrum_core::sim::ImageDirectory<'_>,
    ) -> Result<(), &'static str> {
        if directory
            .identities()
            .any(|id| id.0 == 0 || id.0 > self.next_entity)
        {
            return Err("an entity exceeds the image identity counter");
        }
        if self.players.roster.iter().any(|seat| {
            seat.character
                .is_some_and(|entity| !directory.contains(entity.stable()))
        }) {
            return Err("roster character is not in the world");
        }
        for entity in self
            .hierarchy
            .tree
            .attached_entities()
            .chain(self.hierarchy.tree.hidden_entities())
        {
            if !directory.contains(entity.stable())
                || self
                    .hierarchy
                    .tree
                    .parent(entity)
                    .is_some_and(|parent| !directory.contains(parent.stable()))
            {
                return Err("an entity family references a missing entity");
            }
        }
        Ok(())
    }
}

impl Resources {
    /// The receiving program registers the same ordered providers when it
    /// starts. Names need not be cloned or resolved from untrusted input.
    pub(crate) fn write_image(&self, digest: &mut Digest<'_>) {
        (self.active().count() as u64).encode(digest);
        for slot in self.active() {
            self.epoch().schema(slot.value.as_ref()).encode(digest);
            slot.local.encode(digest);
            slot.value.encode_value(digest);
        }
    }

    pub(crate) fn read_image(
        layout: &Self,
        reader: &mut StateReader<'_>,
        content: &crate::content::Catalog,
    ) -> Result<Self, StateDecodeError> {
        let count = layout.active().count();
        if u64::decode(reader)? != count as u64 {
            return Err(StateDecodeError::Invalid);
        }
        reader.charge_allocation(
            count
                .checked_mul(size_of::<ResourceSlot>())
                .ok_or(StateDecodeError::Limit)?,
        )?;
        let mut active = Vec::with_capacity(count);
        for slot in layout.active() {
            if u128::decode(reader)? != layout.epoch().schema(slot.value.as_ref())
                || bool::decode(reader)? != slot.local
            {
                return Err(StateDecodeError::Invalid);
            }
            let owner = Some(format!("resource {}", slot.value.label()));
            let value = slot.value.read_image_value(reader, content, owner)?;
            active.push(ResourceSlot::shared(value, slot.local));
        }
        Ok(Self(active, layout.epoch()))
    }
}

pub(crate) fn read_data<T: Data>(reader: &mut StateReader<'_>) -> Result<T, StateDecodeError> {
    T::read(&mut crate::data::DataReader::new(reader)).map_err(|_| StateDecodeError::Invalid)
}

pub(crate) fn read_index(reader: &mut StateReader<'_>) -> Result<usize, StateDecodeError> {
    usize::try_from(u64::decode(reader)?).map_err(|_| StateDecodeError::Limit)
}

pub(crate) fn read_count<T>(
    reader: &mut StateReader<'_>,
    limit: usize,
) -> Result<usize, StateDecodeError> {
    let count = read_index(reader)?;
    if count > limit {
        return Err(StateDecodeError::Limit);
    }
    reader.charge_allocation(
        count
            .checked_mul(size_of::<T>())
            .ok_or(StateDecodeError::Limit)?,
    )?;
    Ok(count)
}

pub(crate) fn text<'a>(reader: &mut StateReader<'a>) -> Result<&'a str, StateDecodeError> {
    let count = read_index(reader)?;
    std::str::from_utf8(reader.read_slice(count)?).map_err(|_| StateDecodeError::Invalid)
}

pub(crate) type ReadValue = fn(
    &mut StateReader<'_>,
    &crate::content::Catalog,
    Option<String>,
) -> Result<super::ValueRef, StateDecodeError>;

pub(crate) fn read_value<T: Data>(
    reader: &mut StateReader<'_>,
    content: &crate::content::Catalog,
    owner: Option<String>,
) -> Result<super::ValueRef, StateDecodeError> {
    reader.charge_allocation(size_of::<T>())?;
    let value = T::read(&mut crate::data::DataReader::checking_for(
        reader, content, owner,
    ))
    .map_err(|_| StateDecodeError::Invalid)?;
    Ok(std::sync::Arc::new(value))
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum ValueKind {
    Command,
    Offer,
}

/// One command or offer type registered by a rule before a world is built.
#[derive(Clone, Copy)]
pub(crate) struct ValueReader {
    pub(crate) kind: ValueKind,
    pub(crate) id: std::any::TypeId,
    pub(crate) label: &'static str,
    pub(crate) identity: fn(crate::ids::Epoch) -> (u128, &'static str),
    pub(crate) read: ReadValue,
}

impl ValueReader {
    pub(crate) fn of<T: Data>(kind: ValueKind) -> Self {
        Self {
            kind,
            id: std::any::TypeId::of::<T>(),
            label: T::SCHEMA,
            identity: |epoch| {
                epoch.choose(
                    (T::SCHEMA_ID, T::SCHEMA),
                    (T::FORMER_SCHEMA_ID, T::FORMER_SCHEMA),
                )
            },
            read: read_value::<T>,
        }
    }
}

pub(crate) type ValueReaders =
    std::collections::BTreeMap<(ValueKind, u128), (std::any::TypeId, &'static str, ReadValue)>;

pub(crate) fn registered(
    program: &crate::scene::Program,
    kind: ValueKind,
    schema: u128,
    reader: &mut StateReader<'_>,
) -> Result<super::ValueRef, StateDecodeError> {
    let (_, name, read) = program
        .image_readers
        .get(&(kind, schema))
        .ok_or(StateDecodeError::Invalid)?;
    read(reader, &program.content, Some((*name).to_owned()))
}

impl Clone for super::ScenePhaseState {
    fn clone(&self) -> Self {
        let mut state = Self::default();
        state.clone_from(self);
        state
    }
    fn clone_from(&mut self, source: &Self) {
        let Self {
            scene,
            scene_value,
            scene_entered,
            scene_entry,
            phase,
            phase_clock,
        } = source;
        self.scene = *scene;
        self.scene_value.clone_from(scene_value);
        self.scene_entered = *scene_entered;
        self.scene_entry = *scene_entry;
        self.phase = *phase;
        self.phase_clock = *phase_clock;
    }
}

impl super::ScenePhaseState {
    fn encode_digest(&self, digest: &mut Digest<'_>) {
        let Self {
            scene,
            scene_value,
            scene_entered,
            scene_entry,
            phase,
            phase_clock,
        } = self;
        ((*scene) as u64).encode(digest);
        if let Some(value) = scene_value {
            value.0.encode_value(digest);
        }
        scene_entered.encode(digest);
        // A first entry carries no additional identity information. Keep its
        // encoding unchanged for retained traces that never leave that entry.
        if (*scene_entry) > 1 {
            digest.bytes(b"thrum scene re-entry");
            (*scene_entry).encode(digest);
        }
        phase.map_or(u64::MAX, |phase| phase as u64).encode(digest);
        phase_clock.write(&mut DataWriter::new(digest));
    }

    fn write_image(&self, sink: &mut Digest<'_>) {
        let Self {
            scene,
            scene_value,
            scene_entered,
            scene_entry,
            phase,
            phase_clock,
        } = self;
        ((*scene) as u64).encode(sink);
        if let Some(value) = scene_value {
            value.0.encode_value(sink);
        }
        scene_entered.encode(sink);
        scene_entry.encode(sink);
        phase
            .map(|index| index as u64)
            .write(&mut DataWriter::new(sink));
        phase_clock.write(&mut DataWriter::new(sink));
    }
    fn read_image(
        reader: &mut StateReader<'_>,
        program: &crate::scene::Program,
        tick: u64,
    ) -> Result<Self, StateDecodeError> {
        use super::SceneValue;
        let invalid = StateDecodeError::Invalid;
        let scene = read_index(reader)?;
        let names = &program.names().0;
        let label = names.get(scene).ok_or(invalid)?;
        let scene_label = program.scene_label(scene);
        let scene_value = Some(SceneValue((label.image)(
            reader,
            &program.content,
            Some(format!("scene {scene_label}")),
        )?));
        let scene_entered = u64::decode(reader)?;
        let scene_entry = u64::decode(reader)?;
        if scene_entered > tick || scene_entry == 0 {
            return Err(invalid);
        }
        let phase = read_data::<Option<u64>>(reader)?
            .map(usize::try_from)
            .transpose()
            .map_err(|_| invalid)?;
        if phase.is_some_and(|index| index >= label.phase_values.len()) {
            return Err(invalid);
        }
        let phase_clock = read_data(reader)?;
        Ok(Self {
            scene,
            scene_value,
            scene_entered,
            scene_entry,
            phase,
            phase_clock,
        })
    }
}

impl Clone for super::RosterState {
    fn clone(&self) -> Self {
        let mut state = Self::default();
        state.clone_from(self);
        state
    }
    fn clone_from(&mut self, source: &Self) {
        let Self {
            roster,
            input,
            away,
            entry_characters,
        } = source;
        self.roster.clone_from(roster);
        self.input.clone_from(input);
        self.away = *away;
        self.entry_characters.clone_from(entry_characters);
    }
}

impl super::RosterState {
    fn encode_digest(&self, digest: &mut Digest<'_>) {
        let Self {
            roster,
            input,
            away: _,
            entry_characters,
        } = self;
        roster.write(&mut DataWriter::new(digest));
        input.encode(digest, roster.is_wide());
        // Preserve the retained encoding for arrivals in seat order, at most one for each of the first seats.
        let mut seats = [None; super::FIRST_SEATS];
        for &event in entry_characters {
            if let Some(seat) = seats.get_mut(event.player.seat()) {
                *seat = Some(event);
            }
        }
        seats.write(&mut DataWriter::new(digest));
        if !entry_characters
            .iter()
            .copied()
            .eq(seats.into_iter().flatten())
        {
            (entry_characters.len() as u64).encode(digest);
            for event in entry_characters {
                event.write(&mut DataWriter::new(digest));
            }
        }
    }

    fn write_image(&self, sink: &mut Digest<'_>) {
        let Self {
            roster,
            input,
            away: _,
            entry_characters,
        } = self;
        roster.write(&mut DataWriter::new(sink));
        input.write_image(sink, roster.is_wide());
        write_list(sink, entry_characters);
    }
    fn read_image(
        reader: &mut StateReader<'_>,
        program: &crate::scene::Program,
        away: crate::Away,
        other_actions: Option<&crate::input::frame::carry::Part>,
    ) -> Result<Self, StateDecodeError> {
        let invalid = StateDecodeError::Invalid;
        let roster = crate::player::Roster::read(&mut crate::data::DataReader::new(reader))
            .map_err(|_| invalid)?;
        let input = match other_actions {
            Some(part) => part.pass_over(&program.input, &roster, reader)?,
            None => crate::input::frame::Maps::read_image(&program.input, &roster, reader)?,
        };
        let entry_characters = read_list(reader, usize::MAX)?;
        Ok(Self {
            roster,
            input,
            away,
            entry_characters,
        })
    }
}

impl Clone for super::TransformHierarchy {
    fn clone(&self) -> Self {
        let mut state = Self::default();
        state.clone_from(self);
        state
    }
    fn clone_from(&mut self, source: &Self) {
        let Self {
            tree,
            tree_before,
            cuts,
        } = source;
        self.tree.clone_from(tree);
        self.tree_before.clone_from(tree_before);
        self.cuts.clone_from(cuts);
    }
}

impl super::TransformHierarchy {
    fn encode_digest(&self, digest: &mut Digest<'_>) {
        let Self {
            tree,
            tree_before: _,
            cuts: _,
        } = self;
        if !tree.empty() {
            tree.encode(digest);
        }
    }

    fn write_image(&self, sink: &mut Digest<'_>) {
        let Self {
            tree,
            tree_before: _,
            cuts: _,
        } = self;
        tree.encode(sink);
    }
    fn read_image(reader: &mut StateReader<'_>, capacity: usize) -> Result<Self, StateDecodeError> {
        let tree = std::sync::Arc::new(Tree::read_image(reader, capacity)?);
        Ok(Self {
            tree,
            tree_before: None,
            cuts: PoseCuts::default(),
        })
    }
}

impl Clone for super::RandomStreams {
    fn clone(&self) -> Self {
        let mut state = Self::default();
        state.clone_from(self);
        state
    }
    fn clone_from(&mut self, source: &Self) {
        let Self { seed, random_runs } = source;
        self.seed = *seed;
        self.random_runs.clone_from(random_runs);
    }
}

impl super::RandomStreams {
    fn encode_digest(&self, digest: &mut Digest<'_>) {
        let Self { seed, random_runs } = self;
        seed.encode(digest);
        (random_runs.iter().filter(|(_, count)| *count != 0).count() as u64).encode(digest);
        for &(name, count) in random_runs {
            if count != 0 {
                let name = crate::names::presented(name);
                (name.len() as u64).encode(digest);
                digest.bytes(name.as_bytes());
                count.encode(digest);
            }
        }
    }

    fn write_image(&self, sink: &mut Digest<'_>) {
        let Self {
            seed: _,
            random_runs,
        } = self;
        (random_runs.len() as u64).encode(sink);
        for &(_, count) in random_runs {
            count.encode(sink);
        }
    }
    fn read_image(
        reader: &mut StateReader<'_>,
        program: &crate::scene::Program,
        seed: u64,
    ) -> Result<Self, StateDecodeError> {
        let invalid = StateDecodeError::Invalid;
        let mut random_runs = program.rule_names.run_counters();
        if read_index(reader)? != random_runs.len() {
            return Err(invalid);
        }
        for (_, counter) in &mut random_runs {
            *counter = u64::decode(reader)?;
        }
        Ok(Self { seed, random_runs })
    }
}

impl Clone for super::AuthorityState {
    fn clone(&self) -> Self {
        let Self {
            restoring,
            entry_counts,
            resources,
            presentation,
            pause,
            commands,
            offers,
            held,
            next_entity,
            stage,
            players,
            hierarchy,
            environment,
            random,
        } = self;
        Self {
            restoring: restoring.clone(),
            entry_counts: *entry_counts,
            resources: resources.clone(),
            presentation: *presentation,
            pause: pause.clone(),
            commands: commands.clone(),
            offers: std::sync::Arc::clone(offers),
            held: held.clone(),
            next_entity: *next_entity,
            stage: stage.clone(),
            players: players.clone(),
            hierarchy: hierarchy.clone(),
            environment: environment.clone(),
            random: random.clone(),
        }
    }
    fn clone_from(&mut self, source: &Self) {
        let Self {
            restoring,
            entry_counts,
            resources,
            presentation,
            pause,
            commands,
            offers,
            held,
            next_entity,
            stage,
            players,
            hierarchy,
            environment,
            random,
        } = source;
        self.restoring.clone_from(restoring);
        self.entry_counts = *entry_counts;
        self.resources.clone_from(resources);
        self.presentation = *presentation;
        self.pause.clone_from(pause);
        self.commands.clone_from(commands);
        self.offers.clone_from(offers);
        self.held.clone_from(held);
        self.next_entity = *next_entity;
        self.stage.clone_from(stage);
        self.players.clone_from(players);
        self.hierarchy.clone_from(hierarchy);
        self.environment.clone_from(environment);
        self.random.clone_from(random);
    }
}

impl StateEncode for super::AuthorityState {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.encode_with_resources(digest, Resources::encode);
    }

    fn is_finite(&self) -> bool {
        PendingChecks(self).is_finite()
    }
}

/// The part of the authority state that still needs a finite check.
/// Saved bytes and digests always use every active resource.
struct PendingChecks<'a>(&'a super::AuthorityState);

impl StateEncode for PendingChecks<'_> {
    fn encode(&self, digest: &mut Digest<'_>) {
        self.0.encode_with_resources(digest, |resources, digest| {
            for slot in resources.active().filter(|slot| !slot.verified) {
                slot.value.encode_value(digest);
            }
        });
    }
}

impl super::AuthorityState {
    fn encode_with_resources(
        &self,
        digest: &mut Digest<'_>,
        include: impl FnOnce(&Resources, &mut Digest<'_>),
    ) {
        let Self {
            restoring,
            entry_counts: _,
            resources,
            presentation: _,
            pause,
            commands,
            offers,
            held,
            next_entity,
            stage,
            players,
            hierarchy,
            environment,
            random,
        } = self;
        if let Some(restore) = restoring {
            restore.encode(digest);
        }
        stage.encode_digest(digest);
        environment.encode_air(digest);
        if let Some(pause) = pause {
            digest.bytes(b"thrum pause");
            pause.game_tick.encode(digest);
            let mut writer = DataWriter::new(digest);
            pause.by.write(&mut writer);
            (pause.waiting_joins.len() as u64).write(&mut writer);
            for player in &pause.waiting_joins {
                player.write(&mut writer);
            }
            // A record with no modal hold digests as a record from before holds.
            if !pause.holds.is_empty() {
                digest.bytes(b"thrum pause holds");
                let mut writer = DataWriter::new(digest);
                (pause.holds.len() as u64).write(&mut writer);
                for player in &pause.holds {
                    player.write(&mut writer);
                }
            }
            if pause.still > 0 || pause.stood {
                digest.bytes(b"thrum hit stop");
                pause.still.encode(digest);
                pause.stood.encode(digest);
            }
        }
        if !commands.is_empty() {
            digest.bytes(b"thrum pending commands");
            (commands.len() as u64).encode(digest);
            for command in commands {
                command.encode_at(digest, resources.epoch());
            }
        }
        offers.encode_at(digest, resources.epoch());
        held.is_some().encode(digest);
        if let Some(request) = held {
            request.encode(digest);
        }
        next_entity.encode(digest);
        random.encode_digest(digest);
        include(resources, digest);
        hierarchy.encode_digest(digest);
        environment.encode_digest(digest);
        players.encode_digest(digest);
    }

    pub(crate) fn write_image(&self, sink: &mut Digest<'_>) {
        let Self {
            restoring: _,
            entry_counts,
            resources,
            presentation: _,
            pause: _,
            commands: _,
            offers: _,
            held: _,
            next_entity,
            stage,
            players,
            hierarchy,
            environment,
            random,
        } = self;
        environment.write_air(sink);
        stage.write_image(sink);
        next_entity.encode(sink);
        // A world image has always stored entry counts between the
        // seed and the counters. The digest omits the entry counts.
        random.seed.encode(sink);
        entry_counts
            .map_or(0_u8, |counts| 1 + u8::from(counts.is_wide()))
            .encode(sink);
        if let Some(counts) = entry_counts {
            counts.write_image(&mut DataWriter::new(sink), environment.space3d);
        }
        random.write_image(sink);
        resources.write_image(sink);
        hierarchy.write_image(sink);
        environment.write_image(sink);
        players.write_image(sink);
        self.write_pending(sink);
    }
    fn write_pending(&self, sink: &mut Digest<'_>) {
        // 0: no pause record; 1: a record with no modal hold, as before holds;
        // 2: a record whose modal holds follow it. 3 and 4 are 1 and 2 with the ticks still to
        // stand for a blow after them.
        let still = self
            .pause
            .as_ref()
            .is_some_and(|pause| pause.still > 0 || pause.stood);
        let holds = self
            .pause
            .as_ref()
            .is_some_and(|pause| !pause.holds.is_empty());
        let tag: u8 = match (&self.pause, holds) {
            (None, _) => 0,
            (Some(_), false) => 1,
            (Some(_), true) => 2,
        };
        (tag + if still { 2 } else { 0 }).encode(sink);
        if let Some(pause) = &self.pause {
            pause.game_tick.encode(sink);
            pause.by.write(&mut DataWriter::new(sink));
            write_list(sink, &pause.waiting_joins);
            if holds {
                write_list(sink, &pause.holds);
            }
            if still {
                pause.still.encode(sink);
                pause.stood.encode(sink);
            }
        }
        self.held.is_some().encode(sink);
        if let Some(held) = &self.held {
            held.encode(sink);
        }
        (self.commands.len() as u64).encode(sink);
        for command in &self.commands {
            command.encode_at(sink, self.resources.epoch());
        }
        self.offers.encode_entries(sink, self.resources.epoch());
        self.restoring.is_some().encode(sink);
        if let Some(assembly) = &self.restoring {
            assembly.encode_payload(sink);
        }
    }

    pub(crate) fn read_image(
        reader: &mut StateReader<'_>,
        program: &crate::scene::Program,
        unseeded: &Self,
        tick: u64,
        capacity: usize,
        other_actions: Option<&crate::input::frame::carry::Part>,
    ) -> Result<Self, StateDecodeError> {
        use super::Transition;
        let invalid = StateDecodeError::Invalid;
        let air = match u16::decode(reader)? {
            1 => None,
            2 => Some(read_data(reader)?),
            _ => return Err(invalid),
        };
        let stage = super::ScenePhaseState::read_image(reader, program, tick)?;
        let scene = stage.scene;
        let (layout, space_cell, away) = program
            .image_scene_layout(scene, &unseeded.resources)
            .ok_or(invalid)?;
        let space3d = program.has_space3d(scene);
        let names = &program.names().0;
        let next_entity = u128::decode(reader)?;
        let seed = u64::decode(reader)?;
        let entry_counts = match u8::decode(reader)? {
            0 => None,
            counted @ (1 | 2) => Some(super::EntryCounts::read_image(
                reader,
                space3d,
                counted == 2,
            )?),
            _ => return Err(invalid),
        };
        let random = super::RandomStreams::read_image(reader, program, seed)?;
        let resources = Resources::read_image(&layout, reader, &program.content)?;
        let hierarchy = super::TransformHierarchy::read_image(reader, capacity)?;
        let environment =
            super::EnvironmentState::read_image(reader, program, scene, space_cell, air)?;
        let players = super::RosterState::read_image(reader, program, away, other_actions)?;
        let pause = read_pause(reader, tick)?;
        let held = if bool::decode(reader)? {
            let tag = u8::decode(reader)?;
            let index = read_index(reader)?;
            Some(match tag {
                0 => Transition::Scene(
                    index,
                    (names.get(index).ok_or(invalid)?.image)(
                        reader,
                        &program.content,
                        Some(format!("scene {}", program.scene_label(index))),
                    )?,
                ),
                1 if index < names[scene].phase_values.len() => Transition::Phase(index),
                _ => return Err(invalid),
            })
        } else {
            None
        };
        let commands = read_commands(reader, program)?;
        let offers =
            crate::input::offer::OfferBook::read_image(reader, program, scene, stage.scene_entry)?
                .into();
        let restoring = if bool::decode(reader)? {
            Some(std::sync::Arc::new(
                crate::game::save::Assembly::read_image(reader, &program.save_decoders)?,
            ))
        } else {
            None
        };
        Ok(Self {
            restoring,
            entry_counts,
            resources,
            stage,
            environment,
            hierarchy,
            random,
            players,
            presentation: unseeded.presentation,
            pause,
            commands,
            offers,
            held,
            next_entity,
        })
    }
}

fn read_commands(
    reader: &mut StateReader<'_>,
    program: &crate::scene::Program,
) -> Result<Vec<crate::input::command::Message>, StateDecodeError> {
    use crate::input::command::Message;
    let count = read_count::<Message>(reader, usize::MAX)?;
    (0..count)
        .map(|_| {
            let player = read_data(reader)?;
            let schema = u128::decode(reader)?;
            let value = registered(program, ValueKind::Command, schema, reader)?;
            Ok(Message { player, value })
        })
        .collect()
}

fn read_pause(
    reader: &mut StateReader<'_>,
    tick: u64,
) -> Result<Option<super::PauseState>, StateDecodeError> {
    let (holds, still) = match u8::decode(reader)? {
        0 => return Ok(None),
        1 => (false, false),
        2 => (true, false),
        3 => (false, true),
        4 => (true, true),
        _ => return Err(StateDecodeError::Invalid),
    };
    let game_tick = u64::decode(reader)?;
    if game_tick > tick {
        return Err(StateDecodeError::Invalid);
    }
    let mut pause = super::PauseState {
        game_tick,
        by: read_data(reader)?,
        waiting_joins: read_list(reader, crate::player::SEAT_COUNT)?,
        holds: Vec::new(),
        still: 0,
        stood: false,
    };
    if holds {
        pause.holds = read_list(reader, crate::player::SEAT_COUNT)?;
        let mut seen = 0_u64;
        for player in &pause.holds {
            let bit = 1_u64 << player.seat().min(63);
            if player.seat() >= crate::player::SEAT_COUNT || seen & bit != 0 {
                return Err(StateDecodeError::Invalid);
            }
            seen |= bit;
        }
        if pause.holds.is_empty() {
            return Err(StateDecodeError::Invalid);
        }
    }
    if still {
        pause.still = u16::decode(reader)?;
        pause.stood = bool::decode(reader)?;
        if pause.still == 0 && !pause.stood {
            return Err(StateDecodeError::Invalid);
        }
    }
    Ok(Some(pause))
}

fn write_list<T: Data>(sink: &mut Digest<'_>, list: &[T]) {
    (list.len() as u64).encode(sink);
    let mut writer = DataWriter::new(sink);
    for value in list {
        value.write(&mut writer);
    }
}

fn read_list<T: Data>(
    reader: &mut StateReader<'_>,
    max: usize,
) -> Result<Vec<T>, StateDecodeError> {
    let count = read_count::<T>(reader, max)?;
    (0..count).map(|_| read_data(reader)).collect()
}
impl super::EntryCounts {
    pub(crate) fn read_image(
        reader: &mut StateReader<'_>,
        space3d: bool,
        wide: bool,
    ) -> Result<Self, StateDecodeError> {
        let mut counts = Self {
            entity: read_data(reader)?,
            piece: read_data(reader)?,
            scene: read_data(reader)?,
            stays: [0; super::SEAT_COUNT],
            piece3d: 0,
        };
        let seats = if wide {
            super::SEAT_COUNT
        } else {
            super::FIRST_SEATS
        };
        for stay in &mut counts.stays[..seats] {
            *stay = read_data(reader)?;
        }
        if space3d {
            counts.piece3d = read_data(reader)?;
        }
        Ok(counts)
    }
}

#[cfg(test)]
mod tests {
    use thrum_core::profile::StateBytes;

    use super::*;
    use crate::{Data, Num, num};

    #[derive(Data)]
    struct Speed(Num);

    #[test]
    fn resources_restore_the_host_value_not_the_local_starting_value() {
        let content = crate::content::Catalog::default();
        let mut world = Resources::default();
        world.install(&Speed(num(2.0)), false);
        world.install(&Speed(num(4.0)), true);
        let mut layout = Resources::default();
        layout.install(&Speed(num(1.0)), false);
        layout.install(&Speed(num(1.0)), true);

        let mut buffer = StateBytes::new(1_024);
        buffer.record(|digest| world.write_image(digest));
        let image = buffer.into_bytes().unwrap();
        let mut input = StateReader::new(&image, 1_024).unwrap();
        let restored = Resources::read_image(&layout, &mut input, &content).unwrap();
        assert!(input.is_finished());
        assert_eq!(restored.get::<Speed>(), Some(&Speed(num(4.0))));

        let mut missing = Resources::default();
        missing.install(&Speed(num(1.0)), true);
        assert!(matches!(
            Resources::read_image(
                &missing,
                &mut StateReader::new(&image, 1_024).unwrap(),
                &content,
            ),
            Err(StateDecodeError::Invalid)
        ));
    }
}
