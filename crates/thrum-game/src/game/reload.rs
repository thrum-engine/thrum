//! World image handoff, shape comparison, and setting range clamping for live code reload.

use std::collections::BTreeMap;
#[cfg(feature = "dev")]
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use thrum_core::{
    profile::{StateBytes, StateDecodeError},
    sim::{GameRuntime, RuleSetIdentity},
};

use super::{Game, TestGame, restart};
use crate::{
    Error, Result,
    data::ImageContext,
    runtime::{Authority, AuthorityState, Resources},
    scene::Program,
};

pub(super) const RELOAD_IDENTITY: RuleSetIdentity =
    RuleSetIdentity(*b"THRUM-CODE-RELOAD-WORLD-IMAGE-V1");
pub(super) const IMAGE_LIMIT: usize = 64 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct NamedSchema {
    pub(crate) name: String,
    pub(crate) schema: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct ResourceShape {
    pub(crate) name: String,
    pub(crate) schema: u128,
    pub(crate) local: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct SceneShape {
    pub(crate) name: String,
    pub(crate) schema: u128,
    pub(crate) phases: Vec<String>,
    pub(crate) resources: Vec<NamedSchema>,
    /// Whether the scene's rules use 3D space or a 3D level, which its image then holds.
    #[serde(default)]
    pub(crate) space3d: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct PrefabShape {
    pub(crate) name: String,
    pub(crate) key: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WorldShape {
    #[serde(default = "crate::ids::Epoch::original")]
    pub(super) epoch: crate::ids::Epoch,
    pub(crate) capacity: usize,
    pub(crate) components: Vec<NamedSchema>,
    pub(crate) global_resources: Vec<ResourceShape>,
    pub(crate) scenes: Vec<SceneShape>,
    pub(crate) prefabs: Vec<PrefabShape>,
    pub(crate) content_records: BTreeMap<u128, String>,
    pub(crate) level_maps: BTreeMap<u128, String>,
    pub(crate) offer_types: BTreeMap<u128, String>,
}

impl WorldShape {
    pub(crate) fn from_parts(
        capacity: usize,
        program: &Program,
        global_resources: &Resources,
    ) -> Self {
        let epoch = program.epoch;
        let components = program
            .columns
            .iter()
            .map(|column| NamedSchema {
                name: epoch.label(column.name, column.schema_name),
                schema: column.schema_id(epoch),
            })
            .collect();
        let global_resources = global_resources
            .entries()
            .map(|(value, local)| ResourceShape {
                name: epoch.label(value.label(), value.name()),
                schema: epoch.schema(value),
                local,
            })
            .collect();
        let scenes = (0..program.scene_plans_count())
            .map(|index| {
                let names = &program.names().0[index];
                let phases = names
                    .phase_values
                    .iter()
                    .map(|value| value.describe())
                    .collect();
                let resources = program
                    .scene_resources(index)
                    .iter()
                    .map(|value| NamedSchema {
                        name: epoch.label(value.label(), value.name()),
                        schema: epoch.schema(value.as_ref()),
                    })
                    .collect();
                SceneShape {
                    name: crate::names::presented(program.scene_label(index)).into_owned(),
                    schema: names.schema,
                    phases,
                    resources,
                    space3d: program.has_space3d(index),
                }
            })
            .collect();
        let prefabs = program
            .prefabs
            .shape_entries()
            .into_iter()
            .map(|(name, key)| PrefabShape { name, key })
            .collect();
        let content_records = program.content.record_names();
        let level_maps = program.content.tile_names.clone();
        let offer_types = program
            .image_readers
            .iter()
            .filter(|&(&(kind, _), _)| kind == crate::data::image::ValueKind::Offer)
            .map(|(&(_, schema), &(_, name, _))| {
                (schema, crate::names::presented(name).into_owned())
            })
            .collect();
        Self {
            epoch,
            capacity,
            components,
            global_resources,
            scenes,
            prefabs,
            content_records,
            level_maps,
            offer_types,
        }
    }

    pub(crate) fn compare(&self, rebuilt: &Self) -> std::result::Result<(), String> {
        if self.epoch != rebuilt.epoch {
            return Err("world digest epoch changed".to_owned());
        }
        if self.capacity != rebuilt.capacity {
            return Err(format!(
                "world capacity changed from {} to {}",
                self.capacity, rebuilt.capacity
            ));
        }
        // A prefab declaration, or a rule's first use of 3D space, can add or remove engine-owned
        // columns such as Origin. Name what the author can change.
        if let Some(reason) = compare_prefabs(&self.prefabs, &rebuilt.prefabs) {
            return Err(reason);
        }
        if let Some(reason) = compare_space3d(&self.scenes, &rebuilt.scenes) {
            return Err(reason);
        }
        if let Some(reason) = compare_named("component", &self.components, &rebuilt.components) {
            return Err(reason);
        }
        if let Some(reason) = compare_resources(&self.global_resources, &rebuilt.global_resources) {
            return Err(reason);
        }
        if let Some(reason) = compare_scenes(&self.scenes, &rebuilt.scenes) {
            return Err(reason);
        }
        Ok(())
    }
}

fn short_name(name: &str) -> &str {
    name.rsplit("::").next().unwrap_or(name)
}

fn compare_named(kind: &str, old: &[NamedSchema], new: &[NamedSchema]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left == right => {}
            Some(right) if left.name == right.name => {
                return Some(format!(
                    "{kind} {} changed its layout",
                    short_name(&left.name)
                ));
            }
            Some(right) => {
                return Some(format!(
                    "{kind} order changed: {} vs {}",
                    short_name(&left.name),
                    short_name(&right.name)
                ));
            }
            None => {
                return Some(format!("{kind} {} was removed", short_name(&left.name)));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("{kind} {} was added", short_name(&added.name)));
    }
    None
}

fn compare_resources(old: &[ResourceShape], new: &[ResourceShape]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left == right => {}
            Some(right) if left.name == right.name => {
                return Some(format!(
                    "resource {} changed its layout",
                    short_name(&left.name)
                ));
            }
            Some(right) => {
                return Some(format!(
                    "resource order changed: {} vs {}",
                    short_name(&left.name),
                    short_name(&right.name)
                ));
            }
            None => {
                return Some(format!("resource {} was removed", short_name(&left.name)));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("resource {} was added", short_name(&added.name)));
    }
    None
}

fn compare_space3d(old: &[SceneShape], new: &[SceneShape]) -> Option<String> {
    let (_, right) = old
        .iter()
        .zip(new)
        .find(|(left, right)| left.name == right.name && left.space3d != right.space3d)?;
    let uses = if right.space3d {
        "now use"
    } else {
        "no longer use"
    };
    Some(format!(
        "the rules of scene {} {uses} 3D space or a 3D level",
        short_name(&right.name)
    ))
}

fn compare_scenes(old: &[SceneShape], new: &[SceneShape]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left.name != right.name => {
                return Some(format!(
                    "scene {} changed to {}",
                    short_name(&left.name),
                    short_name(&right.name)
                ));
            }
            Some(right) if left.schema != right.schema => {
                return Some(format!(
                    "scene {} changed its fields",
                    short_name(&left.name)
                ));
            }
            Some(right) if left.phases != right.phases => {
                let changed_phase = right
                    .phases
                    .iter()
                    .zip(&left.phases)
                    .find_map(|(new_p, old_p)| (new_p != old_p).then_some(new_p.as_str()))
                    .or_else(|| {
                        if right.phases.len() > left.phases.len() {
                            right.phases.get(left.phases.len()).map(String::as_str)
                        } else {
                            left.phases.get(right.phases.len()).map(String::as_str)
                        }
                    })
                    .unwrap_or("phase");
                return Some(format!(
                    "phase {} changed in scene {}",
                    changed_phase,
                    short_name(&left.name)
                ));
            }
            Some(right) => {
                if let Some(reason) =
                    compare_named("scene resource", &left.resources, &right.resources)
                {
                    return Some(format!("{reason} in scene {}", short_name(&left.name)));
                }
            }
            None => {
                return Some(format!("scene {} was removed", short_name(&left.name)));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("scene {} was added", short_name(&added.name)));
    }
    None
}

fn compare_prefabs(old: &[PrefabShape], new: &[PrefabShape]) -> Option<String> {
    for (index, left) in old.iter().enumerate() {
        match new.get(index) {
            Some(right) if left == right => {}
            Some(right) => {
                return Some(format!(
                    "prefab order changed: {} vs {}",
                    left.name, right.name
                ));
            }
            None => {
                return Some(format!("prefab {} was removed", left.name));
            }
        }
    }
    if let Some(added) = new.get(old.len()) {
        return Some(format!("prefab {} was added", added.name));
    }
    None
}

/// A portable world image and shape metadata captured before a live code reload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ReloadImage {
    pub(crate) tick: u64,
    pub(crate) shape: WorldShape,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    solid_layouts: BTreeMap<u128, u64>,
    /// The input in the image, which rules with other actions read past. An older image has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) input: Option<crate::input::frame::carry::Part>,
    /// The lines that made what is in the image, which the world itself does not hold.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "crate::run::makers::Carried::is_empty")]
    pub(crate) made: crate::run::makers::Carried,
    pub(crate) bytes: Vec<u8>,
}

/// Everything carried across a live code reload: the world image and the scene entry fallback.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ReloadHandoff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    beside: Option<super::crew::Side>,
    pub(crate) image: ReloadImage,
    pub(crate) restart: Option<restart::Restart>,
    /// The 3D level that the standing one was last brought up to, as an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level: Option<Vec<u8>>,
    /// Why there is none, when the old code's own level is refused in the world as it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    level_refused: Option<String>,
    /// The weather that the old code opens the running scene under, as an image.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    weather: Option<Vec<u8>>,
    /// What the resources had worked out, which the new code need not do again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    made: Vec<Vec<u8>>,
    /// The controls that a tool holds, whose hand the new page or app takes over.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    held: Vec<super::dev::holds::Held>,
    /// What was set by hand of how the scenes are seen.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "crate::ids::tuning::Tuned::is_empty")]
    tuned: crate::ids::tuning::Tuned,
    /// The save slots that hold something from after this tick, which the game went back to.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    saved_later: BTreeSet<String>,
    /// The screen's clock, so that what moves by it goes on from where it was.
    #[serde(default)]
    seconds: f64,
}

impl ReloadHandoff {
    /// A world to go on from in the code that made it, and the screen's clock there.
    pub(super) const fn at(
        image: ReloadImage,
        restart: Option<restart::Restart>,
        seconds: f64,
    ) -> Self {
        Self {
            beside: None,
            image,
            restart,
            level: None,
            level_refused: None,
            #[cfg(feature = "dev")]
            weather: None,
            made: Vec::new(),
            #[cfg(feature = "dev")]
            held: Vec::new(),
            #[cfg(feature = "dev")]
            tuned: crate::ids::tuning::Tuned::NONE,
            #[cfg(feature = "dev")]
            saved_later: BTreeSet::new(),
            seconds,
        }
    }

    #[cfg(feature = "dev")]
    #[cfg(any(test, not(target_os = "ios")))]
    pub(super) const fn at_seconds(mut self, seconds: f64) -> Self {
        self.seconds = seconds;
        self
    }

    /// The world a recorded turn starts from, for rules that may not be the recording's.
    #[cfg(feature = "dev")]
    pub(super) fn of_turn(mut image: ReloadImage, restart: Option<restart::Restart>) -> Self {
        image.made.before_reload();
        Self {
            beside: None,
            image,
            restart: restart.map(restart::Restart::with_first_counts),
            level: None,
            level_refused: None,
            #[cfg(feature = "dev")]
            weather: None,
            made: Vec::new(),
            held: Vec::new(),
            tuned: crate::ids::tuning::Tuned::NONE,
            #[cfg(feature = "dev")]
            saved_later: BTreeSet::new(),
            seconds: 0.0,
        }
    }
}

/// One setting clamped to the nearest end of its newly declared slider range.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct SettingClamp {
    pub(crate) key: String,
    pub(crate) old_value: f32,
    pub(crate) new_value: f32,
    pub(crate) shared: bool,
}

impl SettingClamp {
    pub(crate) fn diagnostic(&self) -> String {
        format!(
            "setting '{}' clamped from {} to {} to fit its new range",
            self.key, self.old_value, self.new_value
        )
    }
}

/// Result of starting a rebuilt game from a live code reload handoff.
pub(crate) struct ReloadOutcome {
    pub(crate) kept_world: bool,
    pub(crate) diagnostic: Option<String>,
    pub(crate) restart_warning: Option<String>,
    pub(crate) setting_clamps: Vec<SettingClamp>,
}

fn solid_layouts(state: &AuthorityState, program: &Program) -> BTreeMap<u128, u64> {
    state
        .environment
        .level
        .solid_layouts(program.level(state.stage.scene).0, &program.content.tiles)
}

fn check_layouts(
    context: &ImageContext,
    image: &ReloadImage,
    state: &AuthorityState,
    program: &Program,
) -> std::result::Result<(), StateDecodeError> {
    if !image.solid_layouts.is_empty() {
        let layouts = solid_layouts(state, program);
        for (key, hash) in &image.solid_layouts {
            if layouts.get(key) != Some(hash) {
                let name = image
                    .shape
                    .level_maps
                    .get(key)
                    .map_or("unknown map", String::as_str);
                context
                    .issue
                    .get_or_init(|| format!("map '{name}' changed its solid layout"));
                return Err(StateDecodeError::Invalid);
            }
        }
    }
    Ok(())
}

pub(super) fn restore_reload_image(
    runtime: &mut GameRuntime<Authority>,
    authority: &Authority,
    image: &ReloadImage,
) -> std::result::Result<AuthorityState, String> {
    let limit = IMAGE_LIMIT.saturating_add(runtime.image_storage());
    let mut incoming = authority.incoming_image(RELOAD_IDENTITY, image.tick, &image.bytes, limit);
    incoming
        .context
        .record_names
        .clone_from(&image.shape.content_records);
    incoming
        .context
        .map_names
        .clone_from(&image.shape.level_maps);
    incoming
        .context
        .offer_types
        .clone_from(&image.shape.offer_types);
    let actions = image
        .input
        .as_ref()
        .filter(|part| !part.fits(&authority.program.input));
    incoming.restore(runtime, actions, |state, context| {
        check_layouts(context, image, state, &authority.program)
    })
}

impl TestGame {
    /// A time jump starts a new run of this exact build. Loading the last edited
    /// source would replace the catalog even if the host had refused that edit.
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(super) fn revisit(&self, handoff: ReloadHandoff) -> Result<(TestGame, ReloadOutcome)> {
        let mut setup = self.session.saves().storage.hand_on();
        setup.options = self.options_now();
        self.definition.start_reloaded(
            super::Launch {
                diagnostics: crate::fault::Diagnostics::default(),
                value: self.definition.first(),
                overrides: Vec::new(),
                setup,
                crew: None,
                mode: super::SessionMode::Solo,
            },
            handoff,
        )
    }

    pub(crate) fn world_shape(&self) -> WorldShape {
        WorldShape::from_parts(
            self.definition.capacity(),
            self.definition.program(),
            self.session.world().global_resources(),
        )
    }

    pub(crate) fn take_reload_handoff(&self) -> Result<ReloadHandoff> {
        #[cfg(feature = "multiplayer")]
        if self.session.network().match_screen.is_some() {
            return Err(Error::refused(
                "T0312",
                "code reload",
                "code reload is refused in a match; every machine must run the same rules",
                "Leave the match or restart the host and players to iterate on multiplayer rules.",
            ));
        }
        #[cfg(all(feature = "dev", feature = "multiplayer"))]
        if !matches!(self.session.network().dev_access, super::dev::Access::Solo) {
            return Err(Error::refused(
                "T0312",
                "code reload",
                "code reload is refused in a match; every machine must run the same rules",
                "Leave the match or restart the host and players to iterate on multiplayer rules.",
            ));
        }
        let image = self.world_image("code reload")?;
        let restart = restart::Restart::record_struct(self);
        let beside = match self.session.world().runtime().crew_policy() {
            thrum_core::sim::CrewPolicy::Interactive { beside, .. } => {
                beside.map(|side| match side {
                    thrum_core::sim::CrewSide::First => super::crew::Side::First,
                    thrum_core::sim::CrewSide::Second => super::crew::Side::Second,
                })
            }
            _ => None,
        };
        Ok(ReloadHandoff {
            beside,
            image,
            restart,
            level: None,
            level_refused: None,
            #[cfg(feature = "dev")]
            weather: None,
            #[cfg(not(thrum_flat))]
            made: {
                let level = self.level3d();
                let world = self.session.world();
                world
                    .candidate()
                    .derived
                    .ground(&world.state().resources, &level)
                    .map_or_else(Vec::new, |ground| ground.hand_over(&level))
            },
            #[cfg(thrum_flat)]
            made: Vec::new(),
            #[cfg(feature = "dev")]
            held: self.held_by_the_tool(),
            #[cfg(feature = "dev")]
            tuned: self.screens.active().tuned().clone(),
            #[cfg(feature = "dev")]
            saved_later: self.session.saves().storage.saved_later(),
            seconds: self.screens.active().primary().seconds_f64,
        })
    }

    /// The handoff for other code of the same game, which the level that stands is brought up to.
    #[cfg(feature = "dev")]
    pub(crate) fn take_code_handoff(&mut self) -> Result<ReloadHandoff> {
        let mut handoff = self.take_content_handoff()?;
        handoff.image.made.before_reload();
        handoff.weather = self.opening_weather().map(|(_, image)| image);
        Ok(handoff)
    }

    /// The same for the code that runs now, after an edit of the game's data alone.
    #[cfg(feature = "dev")]
    pub(crate) fn take_content_handoff(&mut self) -> Result<ReloadHandoff> {
        let mut handoff = self.take_reload_handoff()?;
        let entry = self.session.world().state().stage.scene_entry;
        let behind = self
            .session
            .services()
            .level_behind
            .clone()
            .filter(|(at, _)| *at == entry);
        if let Some((_, level)) = behind {
            handoff.level = Some(level);
            return Ok(handoff);
        }
        match self.entry_level() {
            Ok(level) => {
                handoff.level = level.and_then(|level| {
                    let mut bytes = StateBytes::new(IMAGE_LIMIT);
                    bytes.record(|sink| level.write_image(&mut crate::data::DataWriter::new(sink)));
                    bytes.into_bytes()
                });
            }
            Err(error)
                if self
                    .session
                    .world()
                    .state()
                    .environment
                    .level3d
                    .recipe
                    .used() =>
            {
                handoff.level_refused = Some(error.to_string());
            }
            Err(_) => {}
        }
        Ok(handoff)
    }

    /// The 3D level this code makes when the running scene is entered in the world as it stands.
    /// None when the scene has none.
    #[cfg(feature = "dev")]
    fn entry_level(&mut self) -> Result<Option<crate::level3d::Recipe>> {
        if !self.session.world().state().environment.space3d {
            return Ok(None);
        }
        let built = std::sync::Arc::default();
        let refused = self.edit(crate::runtime::Operation::Level(std::sync::Arc::clone(
            &built,
        )));
        debug_assert!(refused.is_err(), "building a level changes nothing");
        let built = built.lock().expect("built level").take();
        if built.is_none() {
            refused?;
        }
        Ok(built)
    }

    /// Change the level that stands as far as the new code makes another one. What play has put in
    /// or taken out stays so. When the new level is refused, the next save is compared with
    /// `before` again, as the one that stands is still that.
    #[cfg(feature = "dev")]
    fn follow_level(&mut self, before: Vec<u8>) -> Result {
        let followed = self.bring_level_up(&before);
        if followed.is_err() {
            self.session.services_mut().level_behind =
                Some((self.session.world().state().stage.scene_entry, before));
        }
        followed
    }

    /// The weather that this code opens the running scene under, and its image.
    #[cfg(feature = "dev")]
    fn opening_weather(&self) -> Option<(crate::Weather, Vec<u8>)> {
        let state = self.session.world().state();
        let resources = self.definition.program().scene_resources(state.stage.scene);
        let weather = resources
            .iter()
            .find_map(|value| value.any().downcast_ref::<crate::Weather>())?;
        let mut bytes = StateBytes::new(IMAGE_LIMIT);
        bytes.record(|sink| {
            crate::data::Data::write(weather, &mut crate::data::DataWriter::new(sink));
        });
        Some((*weather, bytes.into_bytes()?))
    }

    /// Bring the weather that the new code names into the world that goes on, where the old code
    /// named another. The air blows on, so the clouds change where they stand.
    #[cfg(feature = "dev")]
    fn follow_weather(&mut self, before: &[u8]) -> Result {
        let Some((weather, _)) = self.opening_weather().filter(|(_, now)| now != before) else {
            return Ok(());
        };
        self.run(move |mut standing: crate::ResMut<'_, crate::Weather>| *standing = weather)?;
        self.begin_here()
    }

    /// Let the recording begin with the world as it is now.
    #[cfg(feature = "dev")]
    fn begin_here(&mut self) -> Result {
        self.session.record_mut().initial_image = Some(self.world_image("code reload")?);
        if self.session.record().initial_digest.is_some() {
            self.session.record_mut().initial_digest = Some(self.digest());
        }
        Ok(())
    }

    #[cfg(feature = "dev")]
    fn bring_level_up(&mut self, before: &[u8]) -> Result {
        let before = thrum_core::profile::StateReader::new(before, IMAGE_LIMIT)
            .and_then(|mut reader| crate::level3d::Recipe::read_image(&mut reader, usize::MAX));
        let (Ok(before), Some(after)) = (before, self.entry_level()?) else {
            return Ok(());
        };
        let standing = &self.session.world().state().environment.level3d.recipe;
        let Some(level) = standing.brought_up(&before, &after) else {
            return Ok(());
        };
        let limit = self
            .definition
            .program()
            .level(self.session.world().state().stage.scene)
            .1;
        if level.piece_count() > limit {
            return Err(crate::level3d::full(limit, "piece slots"));
        }
        self.run(move |mut standing: crate::LevelMut3d<'_>| standing.become_level(level.clone()))?;
        self.begin_here()
    }

    /// The committed world as a portable image, the root a reload or a test's change starts a
    /// recording from.
    pub(crate) fn world_image(&self, subject: &str) -> Result<ReloadImage> {
        let shape = self.world_shape();
        let mut buffer = StateBytes::new(IMAGE_LIMIT);
        self.session
            .world()
            .runtime()
            .write_world_image_with(RELOAD_IDENTITY, &mut buffer, |sink| {
                self.session.world().state().write_image(sink);
            })
            .map_err(|why| Error::invalid(subject, why.to_string()))?;
        let bytes = buffer
            .into_bytes()
            .ok_or_else(|| Error::invalid(subject, "world image exceeds the size limit"))?;
        Ok(ReloadImage {
            tick: self.session.world().tick(),
            shape,
            solid_layouts: solid_layouts(self.session.world().state(), self.definition.program()),
            input: Some(crate::input::frame::carry::Part::of(
                &self.session.world().state().players.input,
                &self.session.world().state().players.roster,
            )),
            #[cfg(feature = "dev")]
            made: {
                let pool = self.session.world().candidate().edit_pool.lock();
                let makers = &pool.expect("structural edit pool").makers;
                let lives = |entity: crate::Entity| {
                    self.session
                        .world()
                        .runtime()
                        .handle(entity.stable())
                        .is_some()
                };
                crate::run::makers::Carried::of(self.session.world().state(), makers, lives)
            },
            bytes,
        })
    }

    /// Capture a portable reload handoff JSON string from this running game.
    ///
    /// ```
    /// let game = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// assert!(game.__take_reload_handoff().is_ok());
    /// ```
    ///
    /// # Errors
    /// The game is in a match or the world image cannot be written.
    #[doc(hidden)]
    pub fn __take_reload_handoff(&self) -> Result<String> {
        let handoff = self.take_reload_handoff()?;
        serde_json::to_string(&handoff)
            .map_err(|error| Error::invalid("code reload", error.to_string()))
    }

    pub(crate) fn clamp_settings_after_reload(&mut self) -> Result<Vec<SettingClamp>> {
        let (_panel, clamps) = self.settings_panel_clamping(true)?;
        for clamp in &clamps {
            if clamp.shared {
                self.queue_clamped_shared_setting(&clamp.key, clamp.new_value)?;
            } else {
                self.apply_clamped_local_setting(&clamp.key, clamp.new_value)?;
            }
        }
        Ok(clamps)
    }
}

impl super::TestSetup {
    /// Start this test setup from a serialized reload handoff JSON string.
    ///
    /// ```
    /// let old = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// let handoff = old.__take_reload_handoff().unwrap();
    /// let (_, kept, _, _, _) = thrum::Game::new("Room")
    ///     .scene(|_: &mut thrum::Scene| {})
    ///     .test_setup()
    ///     .__start_for_reload(&handoff)
    ///     .unwrap();
    /// assert!(kept);
    /// ```
    ///
    /// # Errors
    /// The handoff JSON is malformed or the game fails startup validation.
    #[doc(hidden)]
    #[expect(
        clippy::type_complexity,
        reason = "internal reload test harness tuple avoids exposing extra public SDK types"
    )]
    pub fn __start_for_reload(
        self,
        handoff_json: &str,
    ) -> Result<(TestGame, bool, Option<String>, Option<String>, Vec<String>)> {
        self.game.__start_for_reload(handoff_json)
    }

    /// Replay an in-memory recording with this test setup's content fixtures.
    ///
    /// ```
    /// fn replay(setup: thrum::TestSetup, run: thrum::Recording) -> thrum::Result<thrum::TestGame> {
    ///     setup.__play_run(run)
    /// }
    /// ```
    ///
    /// # Errors
    /// Replay refused the recording.
    #[doc(hidden)]
    pub fn __play_run(self, run: super::Recording) -> Result<TestGame> {
        self.game.play_run(run)
    }
}

impl Game {
    /// Start this game from a serialized reload handoff JSON string, returning the game,
    /// whether the world image was kept, any refusal diagnostic, any scene fallback warning,
    /// and any setting range clamp diagnostics.
    ///
    /// ```
    /// let old = thrum::Game::new("Room").scene(|_: &mut thrum::Scene| {}).test().unwrap();
    /// let handoff = old.__take_reload_handoff().unwrap();
    /// let (_, kept, _, _, _) = thrum::Game::new("Room")
    ///     .scene(|_: &mut thrum::Scene| {})
    ///     .__start_for_reload(&handoff)
    ///     .unwrap();
    /// assert!(kept);
    /// ```
    ///
    /// # Errors
    /// The handoff JSON is malformed or the game fails startup validation.
    #[doc(hidden)]
    #[expect(
        clippy::type_complexity,
        reason = "internal reload test harness tuple avoids exposing extra public SDK types"
    )]
    pub fn __start_for_reload(
        self,
        handoff_json: &str,
    ) -> Result<(TestGame, bool, Option<String>, Option<String>, Vec<String>)> {
        let handoff: ReloadHandoff = serde_json::from_str(handoff_json)
            .map_err(|error| Error::invalid("code reload", error.to_string()))?;
        let (game, outcome) = self.start_for_reload(handoff)?;
        let clamps = outcome
            .setting_clamps
            .iter()
            .map(SettingClamp::diagnostic)
            .collect();
        Ok((
            game,
            outcome.kept_world,
            outcome.diagnostic,
            outcome.restart_warning,
            clamps,
        ))
    }

    pub(crate) fn start_for_reload(
        self,
        handoff: ReloadHandoff,
    ) -> Result<(TestGame, ReloadOutcome)> {
        let first = (self.first)();
        let (definition, launch) = self.compile(first, handoff.image.shape.epoch)?;
        definition.start_reloaded(launch, handoff)
    }
}

impl super::GameDefinition {
    fn start_reloaded(
        self: &std::sync::Arc<Self>,
        mut launch: super::Launch,
        handoff: ReloadHandoff,
    ) -> Result<(TestGame, ReloadOutcome)> {
        #[cfg(not(thrum_flat))]
        let mut handoff = handoff;
        if let Some(side) = handoff.beside {
            launch
                .crew
                .get_or_insert_with(|| super::crew::interactive(Some(side)));
        }
        let seconds = handoff.seconds;
        #[cfg(not(thrum_flat))]
        let ground = std::mem::take(&mut handoff.made);
        #[cfg(feature = "dev")]
        let (level, refused) = (handoff.level.take(), handoff.level_refused.take());
        #[cfg(feature = "dev")]
        let weather = handoff.weather.take();
        #[cfg(feature = "dev")]
        let held = std::mem::take(&mut handoff.held);
        #[cfg(feature = "dev")]
        let tuned = std::mem::take(&mut handoff.tuned);
        #[cfg(feature = "dev")]
        let saved_later = std::mem::take(&mut handoff.saved_later);
        let mut game = self.start(
            launch,
            0,
            super::DEFAULT_HISTORY,
            &restart::Entry::Reload(Box::new(handoff)),
        )?;
        #[cfg_attr(
            not(feature = "dev"),
            expect(unused_mut, reason = "the tools note a level")
        )]
        let mut outcome = game
            .session
            .services_mut()
            .reload_outcome
            .take()
            .expect("reload entry records outcome");
        #[cfg(feature = "dev")]
        {
            *game.screens.active_mut().tuned_mut() = tuned;
        }
        if outcome.kept_world {
            #[cfg(not(thrum_flat))]
            game.session
                .world()
                .candidate()
                .derived
                .navigation
                .take_over(ground);
            game.screens.active_mut().primary_mut().set_clock(seconds);
            #[cfg(feature = "dev")]
            {
                game.session.services_mut().held_before = held;
                let (live, storage) = game.session.checkpoint();
                storage.go_on_with(saved_later, live.state());
            }
        }
        #[cfg(feature = "dev")]
        if outcome.kept_world {
            if let Some(weather) = weather {
                game.follow_weather(&weather)?;
            }
            let refused = level.map_or(refused, |level| {
                game.follow_level(level)
                    .err()
                    .map(|error| error.to_string())
            });
            if let Some(refused) = refused {
                outcome.restart_warning = Some(format!("the level stands as it was: {refused}"));
            }
        }
        Ok((game, outcome))
    }
}

#[cfg(test)]
mod tests {
    use crate::prelude::*;

    #[test]
    fn a_first_or_last_use_of_3d_space_is_named() -> Result {
        fn still(_: Query<'_, &Transform3d>) {}
        fn look(space: Space3d<'_>) {
            let _near = space.within(Vec3::ZERO, 1).count();
        }
        let yard = |looks: bool| {
            Game::new("Yard").scene(move |scene: &mut Scene| {
                scene.rules(still);
                if looks {
                    scene.rules(look);
                }
            })
        };
        for (before, says) in [
            (false, "now use 3D space"),
            (true, "no longer use 3D space"),
        ] {
            let handoff = yard(before).test()?.take_reload_handoff()?;
            let (_, outcome) = yard(!before).start_for_reload(handoff)?;
            assert!(!outcome.kept_world);
            let why = outcome.diagnostic.unwrap_or_default();
            assert!(why.contains(says), "{why}");
        }
        Ok(())
    }

    #[test]
    fn removing_the_last_prefab_names_the_game_declaration() -> Result {
        let after = Game::new("Harbour")
            .scene(|_: &mut Scene| {})
            .test()?
            .world_shape();
        // These disappear together. Origin is an internal column introduced
        // by the first prefab, absent from the game's own source.
        let mut before = after.clone();
        before.components.push(super::NamedSchema {
            name: "thrum::prefab::Origin".into(),
            schema: 1,
        });
        before.prefabs.push(super::PrefabShape {
            name: "buoy".into(),
            key: 2,
        });
        assert_eq!(
            before.compare(&after),
            Err("prefab buoy was removed".into())
        );
        Ok(())
    }
}

#[cfg(all(test, feature = "dev"))]
mod known_tests;

#[cfg(all(test, feature = "dev"))]
mod level_tests {
    use crate::prelude::*;

    const SOLID: Layer = Layer::new("solid");

    /// A yard of three posts, and then as many more as `heights` has.
    fn yard(color: Color, heights: &'static [i32]) -> Game {
        Game::new("Yard").scene(move |scene: &mut Scene| {
            scene.camera(Camera3d::default());
            scene.ground(Ground::flat().on(SOLID));
            scene.on_enter(
                move |mut level: LevelMut3d<'_>, mut entities: Entities<'_>| {
                    for (x, height) in (0..).zip(heights) {
                        let post = Model::cuboid(1, *height, 1).standing().material(color);
                        level.add(post, vec3(x * 4, 0, 0), SOLID);
                    }
                    entities.spawn((Transform3d::at(0, 5, 0),));
                },
            );
        })
    }

    #[test]
    fn a_saved_weather_shows_in_the_world_that_goes_on() -> Result {
        let field = |weather: Weather, tall: i32| {
            Game::new("Field").scene(move |scene: &mut Scene| {
                scene.weather(weather);
                scene.on_enter(move |mut entities: Entities<'_>| {
                    entities.spawn((Transform3d::at(0, tall, 0),));
                });
            })
        };
        let mut game = field(Weather::fair(), 1).test()?;
        game.step_ticks(5)?;
        let handoff = game.take_code_handoff()?;
        let (next, outcome) = field(Weather::storm(), 1).start_for_reload(handoff)?;
        assert!(outcome.kept_world && next.session.world().tick() == game.session.world().tick());
        let now = next.resource::<Weather>()?;
        assert_eq!(now.rain_now(), Weather::storm().rain_now());
        assert_eq!(
            now.air(),
            game.resource::<Weather>()?.air(),
            "the air blows on"
        );

        // What the game made of its weather stays, for as long as the code says the same of it.
        game.run(|mut weather: ResMut<'_, Weather>| *weather = Weather::overcast())?;
        let handoff = game.take_code_handoff()?;
        let (next, _) = field(Weather::fair(), 2).start_for_reload(handoff)?;
        assert_eq!(next.digest(), game.digest());
        Ok(())
    }

    #[test]
    fn a_saved_level_shows_in_the_world_that_goes_on() -> Result {
        let mut game = yard(Color::WHITE, &[1, 2, 3]).test()?;
        game.step_ticks(5)?;
        // Play takes the middle post out and puts a wall in.
        let pieces: Vec<_> = game
            .session
            .world()
            .state()
            .environment
            .level3d
            .drawn()
            .map(|(id, _)| id)
            .collect();
        let middle = pieces[1];
        game.run(move |mut level: LevelMut3d<'_>| {
            assert!(level.remove(middle));
            level.add(Model::cuboid(1, 9, 1).standing(), vec3(0, 0, 8), SOLID);
        })?;

        let digest = game.digest();
        let handoff = game.take_code_handoff()?;
        assert_eq!(game.digest(), digest, "the running world is as it was");
        let (again, _) = yard(Color::WHITE, &[1, 2, 3]).start_for_reload(handoff.clone())?;
        assert_eq!(again.digest(), digest, "the same code changes nothing");

        let (mut next, outcome) = yard(Color::RED, &[4, 2, 3, 6]).start_for_reload(handoff)?;
        assert!(outcome.kept_world && outcome.restart_warning.is_none());
        assert_eq!(
            (
                next.session.world().tick(),
                next.count::<With<Transform3d>>()
            ),
            (game.session.world().tick(), 1)
        );
        let height = |game: &crate::TestGame, x: i32, z: i32| game.level3d().ground_height(x, z);
        assert_eq!(
            height(&next, 0, 0),
            Some(num(4.0)),
            "the first post is higher"
        );
        assert_eq!(
            height(&next, 4, 0),
            Some(Num::ZERO),
            "the middle one is still out"
        );
        assert_eq!(height(&next, 8, 0), Some(num(3.0)));
        assert_eq!(height(&next, 12, 0), Some(num(6.0)), "a new one stands");
        assert_eq!(height(&next, 0, 8), Some(num(9.0)), "and what play put in");
        let shown: Vec<_> = next
            .session
            .world()
            .state()
            .environment
            .level3d
            .drawn()
            .collect();
        let red = |index: usize| {
            matches!(shown[index].1, crate::level3d::Drawn::Model(model, _)
                if model.material == Color::RED.into())
        };
        assert_eq!([0, 1, 2, 3].map(red), [true, true, false, true]);
        assert_eq!(
            shown[0].0, pieces[0],
            "a rule's handle still names its piece"
        );
        next.step()?;

        // A save whose level is refused changes nothing and says so. The one that puts it right is
        // compared with the level that stands.
        let digest = next.digest();
        let mut standing = next;
        for (heights, code) in [(&[4, 2, 0, 6][..], "T0609"), (&[1; 300][..], "T0607")] {
            let handoff = standing.take_code_handoff()?;
            let (bad, outcome) = yard(Color::BLUE, heights).start_for_reload(handoff)?;
            let said = outcome.restart_warning.unwrap_or_default();
            assert!(outcome.kept_world && said.contains(code), "{said:?}");
            assert_eq!(bad.digest(), digest);
            standing = bad;
        }
        let handoff = standing.take_code_handoff()?;
        let (mut next, outcome) = yard(Color::RED, &[5, 2, 3, 6]).start_for_reload(handoff)?;
        assert!(outcome.restart_warning.is_none());
        assert_eq!(height(&next, 0, 0), Some(num(5.0)));
        assert_eq!(height(&next, 4, 0), Some(Num::ZERO));

        // The next save starts from the level that stands now.
        let handoff = next.take_code_handoff()?;
        let (last, _) = yard(Color::RED, &[4, 2]).start_for_reload(handoff)?;
        assert_eq!(height(&last, 8, 0), Some(Num::ZERO));
        assert_eq!(height(&last, 0, 8), Some(num(9.0)));
        Ok(())
    }

    #[test]
    fn a_piece_changes_after_others_were_put_in_before_it() -> Result {
        /// Balls up in the air, and then two posts.
        fn posts(color: Color, balls: i32) -> Game {
            Game::new("Yard").scene(move |scene: &mut Scene| {
                scene.camera(Camera3d::default());
                scene.on_enter(move |mut level: LevelMut3d<'_>| {
                    for x in 0..balls {
                        level.place(Model::sphere(1), vec3(x, 9, 0));
                    }
                    for x in 0..2 {
                        level.add(
                            Model::cuboid(1, 2, 1).material(color),
                            vec3(x * 4, 0, 0),
                            SOLID,
                        );
                    }
                });
            })
        }
        let mut game = posts(Color::WHITE, 0).test()?;
        for (color, balls) in [(Color::WHITE, 5), (Color::RED, 0), (Color::RED, 1)] {
            let handoff = game.take_code_handoff()?;
            game = posts(color, balls).start_for_reload(handoff)?.0;
            let solids = |game: &crate::TestGame| {
                let level = &game.session.world().state().environment.level3d;
                let drawn = level.drawn().map(|(_, drawn)| format!("{drawn:?}"));
                let mut drawn: Vec<_> = drawn.collect();
                drawn.sort();
                drawn
            };
            assert_eq!(solids(&game), solids(&posts(color, balls).test()?));
        }
        Ok(())
    }

    #[test]
    fn a_saved_level_leaves_one_that_a_rule_has_loaded_alone() -> Result {
        let mut game = yard(Color::WHITE, &[1, 2]).test()?;
        game.run(|mut level: LevelMut3d<'_>| {
            level.clear();
            level.add(Model::cuboid(1, 9, 1).standing(), vec3(0, 0, 8), SOLID);
        })?;
        let digest = game.digest();
        let handoff = game.take_code_handoff()?;
        let (next, _) = yard(Color::WHITE, &[1, 2, 3]).start_for_reload(handoff)?;
        assert_eq!(next.digest(), digest);
        Ok(())
    }
}
