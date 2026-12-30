//! Values carried into a fresh session. Describe and compare the old
//! layout before decoding. No handle to either running game crosses here.
use std::collections::BTreeMap;
#[cfg(feature = "dev")]
use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::{data::ImageContext, execution::program::Program, runtime::Resources};
mod restart;
pub(in crate::game) use restart::Restart;
mod compatibility;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct NamedSchema {
    name: String,
    schema: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct ResourceShape {
    name: String,
    schema: u128,
    local: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct SceneShape {
    name: String,
    schema: u128,
    phases: Vec<String>,
    resources: Vec<NamedSchema>,
    /// Whether the scene's rules use 3D space or a 3D level, which its image then holds.
    #[serde(default)]
    space3d: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct PrefabShape {
    name: String,
    key: u128,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub(in crate::game) struct WorldShape {
    #[serde(default = "crate::ids::Epoch::original")]
    epoch: crate::ids::Epoch,
    capacity: usize,
    components: Vec<NamedSchema>,
    global_resources: Vec<ResourceShape>,
    scenes: Vec<SceneShape>,
    prefabs: Vec<PrefabShape>,
    content_records: BTreeMap<u128, String>,
    level_maps: BTreeMap<u128, String>,
    offer_types: BTreeMap<u128, String>,
    // Older handoffs only kept the number of counters in the binary image.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    random_rules: Vec<String>,
}

impl WorldShape {
    pub(in crate::game) fn from_parts(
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
                let names = &program.names().ordered()[index];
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
                    name: names.published().to_owned(),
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
            .offers()
            .map(|(schema, name)| (schema, crate::names::presented(name).into_owned()))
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
            random_rules: program
                .rule_names
                .counter_names()
                .map(str::to_owned)
                .collect(),
        }
    }

    pub(in crate::game) const fn epoch(&self) -> crate::ids::Epoch {
        self.epoch
    }

    /// The decoder names an old reference only when a stored value uses it.
    pub(in crate::game) fn name_references(&self, context: &mut ImageContext) {
        context.record_names.clone_from(&self.content_records);
        context.map_names.clone_from(&self.level_maps);
        context.offer_types.clone_from(&self.offer_types);
    }
}

/// A portable world image and shape metadata captured before a live code reload.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ReloadImage {
    pub(in crate::game) tick: u64,
    pub(in crate::game) shape: WorldShape,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub(in crate::game) solid_layouts: BTreeMap<u128, u64>,
    /// The input in the image, which rules with other actions read past. An older image has none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::game) input: Option<crate::input::frame::carry::Part>,
    /// The lines that made what is in the image, which the world itself does not hold.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "crate::run::makers::Carried::is_empty")]
    pub(in crate::game) made: crate::run::makers::Carried,
    pub(in crate::game) bytes: Vec<u8>,
}

/// The recorded world and the controls that had left their defaults at that very tick.
/// A tick number alone can name a different world after a branch.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(in crate::game) struct RecordingOrigin {
    digest: u64,
    moved: Option<Vec<String>>,
}

impl RecordingOrigin {
    pub(in crate::game) const fn new(digest: u64, moved: Option<Vec<String>>) -> Self {
        Self { digest, moved }
    }

    /// The caller must match this image to its recorded world before using the settings.
    pub(in crate::game) fn settings_at(
        self,
        tick: u64,
        digest: u64,
    ) -> crate::Result<Option<Vec<String>>> {
        if self.digest != digest {
            return Err(crate::Error::invalid(
                "start state",
                format!("the image at tick {tick} is from another world"),
            ));
        }
        Ok(self.moved)
    }
}

/// Everything carried across a live code reload: the world image and the scene entry fallback.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct ReloadHandoff {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::game) beside: Option<crate::game::crew::Side>,
    /// Older handoffs do not say. An ordinary code reload needs only the image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::game) origin: Option<RecordingOrigin>,
    pub(in crate::game) image: ReloadImage,
    pub(in crate::game) restart: Option<Restart>,
    /// The 3D level that the standing one was last brought up to, as an image.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::game) level: Option<Vec<u8>>,
    /// Why there is none, when the old code's own level is refused in the world as it stands.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::game) level_refused: Option<String>,
    /// The weather that the old code opens the running scene under, as an image.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(in crate::game) weather: Option<Vec<u8>>,
    /// What the resources had worked out, which the new code need not do again.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::game) made: Vec<Vec<u8>>,
    /// The controls that a tool holds, whose hand the new page or app takes over.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(in crate::game) held: Vec<super::held::Held>,
    /// What was set by hand of how the scenes are seen.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "crate::ids::tuning::Tuned::is_empty")]
    pub(in crate::game) tuned: crate::ids::tuning::Tuned,
    /// The save slots that hold something from after this tick, which the game went back to.
    #[cfg(feature = "dev")]
    #[serde(default, skip_serializing_if = "BTreeSet::is_empty")]
    pub(in crate::game) saved_later: BTreeSet<String>,
    /// The screen's clock, so that what moves by it goes on from where it was.
    #[serde(default)]
    pub(in crate::game) seconds: f64,
}

impl ReloadHandoff {
    /// A world to go on from in the code that made it, and the screen's clock there.
    pub(in crate::game) const fn at(
        image: ReloadImage,
        restart: Option<Restart>,
        seconds: f64,
        origin: Option<RecordingOrigin>,
    ) -> Self {
        Self {
            beside: None,
            origin,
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
    pub(in crate::game) const fn at_seconds(mut self, seconds: f64) -> Self {
        self.seconds = seconds;
        self
    }

    /// The world a recorded turn starts from, for rules that may not be the recording's.
    #[cfg(feature = "dev")]
    pub(in crate::game) fn of_turn(mut image: ReloadImage, restart: Option<Restart>) -> Self {
        image.made.before_reload();
        Self::at(image, restart.map(Restart::with_first_counts), 0.0, None)
    }
}

use crate::settings::SettingClamp;
/// Result of starting a rebuilt game from a live code reload handoff.
pub(crate) struct ReloadOutcome {
    pub(in crate::game) kept_world: bool,
    pub(in crate::game) diagnostic: Option<String>,
    pub(in crate::game) restart_warning: Option<String>,
    pub(in crate::game) setting_clamps: Vec<SettingClamp>,
}
