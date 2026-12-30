use sha2::{Digest, Sha256};
use thrum_core::sim::RuleSetIdentity;

use super::{Game, Result};
use crate::{Data, data::DataWriter, runtime::ValueRef};
use thrum_core::profile::StateBytes;

fn validate_lobby(game: &Game, start: &dyn crate::runtime::Value) -> Result {
    if start.id() == std::any::TypeId::of::<super::Lobby>()
        || !game
            .description
            .scenes
            .iter()
            .filter_map(|scene| scene.as_ref().ok())
            .any(|(names, _)| names.id == start.id())
    {
        return Err(crate::Error::invalid(
            "lobby",
            "the Start scene must be a registered play scene",
        ));
    }
    Ok(())
}

// Handshake identity is not a digest of a running world. In particular a
// seed, startup save, or the absence of a local host seat cannot change it.
pub(in crate::game) fn describe(game: &Game) -> Result<Identity> {
    let description = &game.description;
    let mut hash = Identity(Sha256::new());
    hash.field(b"thrum-sdk-match-7");
    hash.field(&crate::data::WORLD_DIGEST_EPOCH.to_le_bytes());
    for build in [
        env!("THRUM_SIMULATION_BUILD"),
        thrum_core::SIMULATION_BUILD,
        thrum_sim2d::SIMULATION_BUILD,
        thrum_network::SIMULATION_BUILD,
        thrum_derive::simulation_build!(),
    ] {
        hash.field(build.as_bytes());
    }
    // A native 2D authority and its small browser guest run the same simulation.
    #[cfg(not(thrum_flat))]
    if description.page_needs().spatial {
        for build in [
            thrum_sim3d::SIMULATION_BUILD,
            thrum_land::SIMULATION_BUILD,
            thrum_dynamics3d::SIMULATION_BUILD,
        ] {
            hash.field(build.as_bytes());
        }
    }
    hash.field(description.name.as_bytes());
    hash.field(&description.rate.to_le_bytes());
    hash.field(&description.capacity.to_le_bytes());
    if let Some(rules) = description.rules_module {
        hash.field(rules.package().as_bytes());
        hash.field(rules.digest().unwrap_or_default().as_bytes());
    }
    if let Some(options) = &description.multiplayer {
        hash.number(options.fewest());
        hash.number(options.seat_limit());
        hash.field(&options.grace_ticks(description.rate).to_le_bytes());
        hash.field(&[options.pausing as u8]);
        // Pause requests carry modal holds: a build from before
        // them means something else by a pause request, so it may not join.
        hash.field(b"pause holds");
    }
    hash.value((game.first)().as_ref())?;
    if let Some(start) = &description.lobby_start {
        validate_lobby(game, start.as_ref())?;
        hash.value(start.as_ref())?;
    }
    if let Some(checkpoint) = &description.lobby_checkpoint {
        let (slot, decoder, layout, max, selector) = checkpoint.manifest();
        hash.field(slot.as_bytes());
        hash.declaration(decoder);
        hash.field(&layout.to_le_bytes());
        hash.number(max);
        hash.declaration(selector.unwrap_or_default());
    }
    if let Some(selector) = &description.lobby_selector {
        hash.declaration(selector.name);
    }
    hash.number(description.persisted.len());
    for saved in &description.persisted {
        let (slot, kind, layout, personal) = saved.match_descriptor();
        hash.field(slot.as_bytes());
        hash.declaration(kind);
        hash.field(&layout.to_le_bytes());
        hash.field(&[u8::from(personal)]);
    }
    hash.number(description.captures.len());
    for capture in &description.captures {
        let (kind, layout, max, reader, condition) = capture.match_descriptor();
        hash.declaration(kind);
        hash.field(&layout.to_le_bytes());
        hash.number(max);
        hash.declaration(reader);
        hash.declaration(condition.unwrap_or_default());
    }
    hash.number(description.resources.len());
    for value in &description.resources {
        hash.value(value.as_ref())?;
    }
    let mut sources: Vec<_> = description
        .content
        .iter()
        .map(crate::content::Source::match_source)
        .collect();
    sources.sort_unstable();
    hash.number(sources.len());
    for (name, schema, folder) in sources {
        hash.field(name.as_bytes());
        hash.field(&schema.to_le_bytes());
        hash.field(folder.as_os_str().as_encoded_bytes());
    }
    hash.number(description.columns.len());
    for column in &description.columns {
        hash.field(&column.stable_schema().0.to_le_bytes());
    }
    hash.number(description.scenes.len());
    for scene in &description.scenes {
        let (names, scene) = scene
            .as_ref()
            .map_err(|why| crate::Error::invalid(&description.name, why.to_string()))?;
        let scene = &scene.plan;
        hash.declaration(scene.label);
        hash.field(&names.schema.to_le_bytes());
        hash.scene_rules(scene, &names.phase_values, description);
        hash.tiles(&scene.tiles);
        let mut callbacks = Vec::new();
        scene.auxiliary_callback_names(&mut callbacks);
        hash.number(callbacks.len());
        for callback in callbacks {
            hash.declaration(callback);
        }
        hash.number(scene.resources.len());
        for value in &scene.resources {
            hash.value(value.as_ref())?;
        }
        hash.number(names.phase_values.len());
        for value in &names.phase_values {
            hash.value(value.as_ref())?;
        }
    }
    Ok(hash)
}

pub(in crate::game) struct Identity(Sha256);

impl Identity {
    // Use the layouts the replica will actually decode, not a second traversal
    // of declarations. Command slots are positional and maps are ordered.
    pub(in crate::game) fn action_wire(&mut self, program: &crate::execution::program::Program) {
        let maps = program.input.wire_layout();
        self.number(maps.len());
        for (name, schema, axis_bits, action_bytes) in maps {
            self.declaration(name);
            self.data(&schema);
            self.number(axis_bits);
            self.number(action_bytes);
        }
        let commands = program.command_readers.ordered();
        self.number(commands.len());
        for reader in commands {
            self.declaration(reader.name);
            self.data(&reader.schema);
        }
        // A setting slot indexes the editable groups, independently of resource order.
        let settings = program.shared_settings.wire();
        if settings.len() != 0 {
            self.field(b"shared settings");
            self.number(settings.len());
            for (name, schema, _) in settings {
                self.declaration(name);
                self.data(&schema);
            }
        }
        self.number(usize::from(program.lobby_setup.is_some()));
        if let Some(setup) = program.lobby_setup {
            self.declaration(setup.name);
            self.data(&setup.schema);
        }
        let decoders = program.save_decoders.ordered();
        self.number(decoders.len());
        for decoder in decoders {
            self.declaration(decoder.name);
            self.field(&decoder.layout.to_le_bytes());
            self.number(decoder.max);
        }
        self.number(program.columns.len());
        for column in &program.columns {
            self.field(&column.stable_schema().0.to_le_bytes());
        }
        let images = program.image_readers.keys();
        self.number(images.len());
        for &(kind, schema) in images {
            self.field(&[kind as u8]);
            self.field(&schema.to_le_bytes());
        }
        self.number(program.profiles.len());
        for profile in &program.profiles {
            self.field(profile.slot.name().as_bytes());
            self.number(profile.limit);
        }
    }

    pub(in crate::game) fn finish(
        mut self,
        prefabs: &crate::prefab::Catalog,
        content: &crate::content::Catalog,
    ) -> Result<RuleSetIdentity> {
        let prefabs = prefabs.entries();
        self.number(prefabs.len());
        let mut visited = std::collections::HashMap::new();
        for prefab in prefabs {
            self.prefab(prefab, &mut visited)?;
        }
        let records = content.match_records();
        self.number(records.len());
        for ((kind, schema, name), digest) in records {
            self.field(kind.as_bytes());
            self.field(&schema.to_le_bytes());
            self.field(name.as_bytes());
            self.field(digest);
        }
        // What is solid, and what stands in a level, is read by the rules like a record.
        #[cfg(not(thrum_flat))]
        if let Some(print) = content.scenery.print() {
            self.field(&print.to_le_bytes());
        }
        Ok(RuleSetIdentity(self.0.finalize().into()))
    }

    fn prefab(
        &mut self,
        prefab: &crate::prefab::Prepared,
        visited: &mut std::collections::HashMap<usize, usize>,
    ) -> Result {
        // The first encounter writes the complete template. A repeated child
        // writes a zero-length key (a real key has 16 bytes) and its first
        // encounter number. Addresses never enter the handshake.
        let address = std::ptr::from_ref(prefab).addr();
        if let Some(&earlier) = visited.get(&address) {
            self.field(&[]);
            self.number(earlier);
            return Ok(());
        }
        visited.insert(address, visited.len());
        self.data(&prefab.key());
        self.data(&prefab.disabled);
        let mut required: Vec<_> = prefab
            .required()
            .iter()
            .map(|column| column.stable_schema().0)
            .collect();
        required.sort_unstable();
        self.number(required.len());
        for schema in required {
            self.data(&schema);
        }
        let mut fields: Vec<_> = prefab.match_fields().collect();
        fields.sort_unstable_by_key(|(schema, _)| *schema);
        self.number(fields.len());
        for (schema, value) in fields {
            self.data(&schema);
            self.value(value)?;
        }
        self.number(prefab.children.len());
        for child in &prefab.children {
            self.data(&child.part);
            self.prefab(&child.value, visited)?;
        }
        Ok(())
    }
    fn declaration(&mut self, key: &str) {
        self.field(crate::names::presented(key).as_bytes());
    }

    fn field(&mut self, value: &[u8]) {
        self.number(value.len());
        self.0.update(value);
    }

    fn number(&mut self, value: usize) {
        self.0.update((value as u64).to_le_bytes());
    }

    fn scene_rules(
        &mut self,
        scene: &crate::execution::scene::Plan,
        phases: &[ValueRef],
        description: &crate::game::host::description::Description,
    ) {
        let accepted: Vec<_> = description
            .scenes
            .iter()
            .filter_map(|known| known.as_ref().ok())
            .map(|(names, _)| u8::from(scene.accepts.contains_key(&names.id)))
            .collect();
        self.field(&accepted);
        self.data(&scene.away);
        self.data(&scene.space_cell.as_ref().map(|size| size.0));
        self.number(scene.level_limit());
        self.data(&scene.ground.as_ref().and_then(|ground| ground.layer));
        #[cfg(not(thrum_flat))]
        if let Some(land) = scene.ground.as_ref().and_then(crate::Ground::land) {
            // The rules' source, which this names already, holds the function of its heights.
            let (width, depth) = land.size();
            self.field(b"land");
            self.data(&land.cell());
            self.data(&[width as u64, depth as u64]);
            self.data(&land.soils_name());
        }
        if let Some((position, name, prefab)) = scene.match_player_spawn() {
            self.number(position + 1);
            self.declaration(name);
            self.data(&prefab);
        } else {
            self.number(0);
        }
        self.schedule(scene, phases, description.rate);
    }

    fn schedule(&mut self, scene: &crate::execution::scene::Plan, phases: &[ValueRef], rate: u32) {
        self.number(scene.first_phase.map_or(0, |phase| phase + 1));
        self.number(phases.len());
        self.number(scene.main.len());
        for (phase, rule) in &scene.main {
            self.number(phase.map_or(0, |phase| phase + 1));
            self.rule(rule, rate, phases);
        }
        self.rules(&scene.enter, rate, phases);
        self.rules(&scene.exit, rate, phases);
        self.number(scene.phases.len());
        for phase in &scene.phases {
            self.rules(&phase.enter, rate, phases);
            self.rules(&phase.exit, rate, phases);
            match &phase.duration {
                None => self.field(&[0]),
                Some(crate::execution::callbacks::Duration::Fixed(duration)) => {
                    self.field(&[1]);
                    self.field(&duration.ticks(rate).to_le_bytes());
                }
                Some(crate::execution::callbacks::Duration::Read(read)) => {
                    self.field(&[2]);
                    self.declaration(read.name);
                }
            }
            match &phase.expiry {
                None => self.field(&[0]),
                Some(crate::execution::scene::Expiry::Phase(next)) => {
                    self.field(&[1]);
                    self.number(*next);
                }
                Some(crate::execution::scene::Expiry::Run(rules)) => {
                    self.field(&[2]);
                    self.rules(rules, rate, phases);
                }
            }
        }
    }

    fn rules(&mut self, rules: &[crate::execution::Rule], rate: u32, phases: &[ValueRef]) {
        self.number(rules.len());
        for rule in rules {
            self.rule(rule, rate, phases);
        }
    }

    fn rule(&mut self, rule: &crate::execution::Rule, rate: u32, phases: &[ValueRef]) {
        self.declaration(rule.invoke.name);
        self.field(&[
            u8::from(rule.control),
            u8::from(rule.unpredicted),
            u8::from(rule.even_when_paused),
        ]);
        let cadence = rule
            .cadence
            .map_or(0, |interval| interval.ticks(rate).max(1));
        self.field(&cadence.to_le_bytes());
        // Use the rule's own predicate on every possible phase, including
        // no phase. A tuple and stacked selectors need their effective set.
        let allowed: Vec<_> = std::iter::once(None)
            .chain(phases.iter().map(|phase| Some(phase.any())))
            .map(|phase| u8::from(rule.allows_phase(phase)))
            .collect();
        self.field(&allowed);
        self.number(rule.conditions.len());
        for condition in &rule.conditions {
            self.declaration(condition.name);
        }
    }

    fn tiles(&mut self, tiles: &crate::Tileset) {
        self.data(&tiles.match_tile_size());
        let glyphs = tiles.match_glyphs();
        self.number(glyphs.len());
        for (glyph, spawn) in glyphs {
            self.data(&glyph);
            self.declaration(spawn.unwrap_or_default());
        }
    }

    fn data<T: Data>(&mut self, value: &T) {
        let mut bytes = StateBytes::new(T::MAX_ENCODED_BYTES);
        bytes.record(|digest| value.write(&mut DataWriter::new(digest)));
        self.field(&bytes.into_bytes().expect("bounded declaration data"));
    }

    fn value(&mut self, value: &dyn crate::data::value::Value) -> Result {
        self.field(&value.schema().to_le_bytes());
        let bytes = crate::data::value::encode(value).ok_or_else(|| {
            crate::Error::invalid(value.label(), "starting value exceeds identity limit")
        })?;
        self.field(&bytes);
        Ok(())
    }
}
