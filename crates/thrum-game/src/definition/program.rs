//! An immutable schedule. Its column descriptions are shared, its permits belong to a run.
use super::column::Column;
use super::scene::{Duration, Names, SpawnCallback};
use crate::{
    Error, Result,
    prefab::Catalog,
    rule::{Rule, RuleNames, access::Signature},
};
use std::{any::TypeId, sync::Arc};
use thrum_core::sim::AccessMode;
mod schedule;

pub(crate) struct Program {
    pub(crate) epoch: crate::ids::Epoch,
    pub(crate) schedule: Schedule,
    pub(crate) columns: Vec<Column>,
    pub(crate) rule_names: RuleNames,
    pub(crate) prefabs: Arc<Catalog>,
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    pub(crate) content: Arc<crate::content::Catalog>,
    pub(crate) save_decoders: Vec<crate::game::save::Decoder>,
    #[cfg(feature = "multiplayer")]
    pub(crate) continue_scene: Option<crate::game::multiplayer::lobby::Selector>,
    #[cfg(feature = "multiplayer")]
    pub(crate) lobby_setup: Option<crate::game::multiplayer::lobby::SetupWire>,
    #[cfg(feature = "multiplayer")]
    pub(crate) profiles: Vec<crate::game::save::profile::Spec>,
    pub(crate) image_readers: crate::data::image::ValueReaders,
    pub(crate) command_readers: Vec<crate::input::command::CommandReader>,
    pub(crate) input: crate::input::frame::Maps,
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(crate) library_set: usize,
}

pub(crate) struct Schedule {
    names: Arc<Names>,
    slots: Vec<Slot>,
    scenes: Vec<ScenePlan>,
    rate: u32,
}

impl Schedule {
    pub(crate) fn new(names: Names, slots: Vec<Slot>, scenes: Vec<ScenePlan>, rate: u32) -> Self {
        Self {
            names: Arc::new(names),
            slots,
            scenes,
            rate,
        }
    }
}

pub(crate) struct ScenePlan {
    pub(crate) space_cell: Option<crate::CellSize>,
    /// A rule reads colliders in space or edits a 3D level.
    pub(crate) space3d: bool,
    #[cfg(not(thrum_flat))]
    pub(crate) floor: crate::level3d::Floor,
    pub(crate) tiles: Arc<crate::Tileset>,
    pub(crate) level_limit: usize,
    pub(crate) label: &'static str,
    pub(crate) resources: Vec<crate::data::value::ValueRef>,
    pub(crate) first_phase: Option<usize>,
    pub(crate) signatures: Vec<(&'static str, Signature)>,
    pub(crate) controls: Vec<(Option<usize>, &'static str, Signature)>,
    pub(crate) away: crate::Away,
    pub(crate) accepts: Vec<TypeId>,
    pub(crate) deals: Arc<[(&'static str, TypeId)]>,
    pub(crate) paused_command_readers: Vec<(Option<usize>, TypeId)>,
    /// Every kind of command that some rule of the scene reads.
    pub(crate) commands: Vec<TypeId>,
    /// Whether the scene names the 2D step and the 3D one.
    pub(crate) steps: [bool; 2],
}

pub(crate) struct Slot {
    pub(crate) step: Arc<Step>,
    pub(crate) columns: Vec<(Column, AccessMode)>,
    pub(crate) writes_structure: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum SpawnAt {
    AfterAdmission,
    Tick,
    Expiry(usize),
    Exit(Option<usize>),
    SceneEntry,
    PhaseEntry(usize),
}

pub(crate) enum Step {
    Manual,
    Main(usize, Option<usize>, Rule),
    Spawn(usize, usize, SpawnAt, Arc<SpawnCallback>),
    Expire(usize, usize, Option<usize>),
    ExpiryRule(usize, usize, Rule),
    Choose,
    Exit(usize, Option<usize>, Rule),
    Install,
    EnterScene(usize, Rule),
    SelectPhase,
    EnterPhase(usize, usize, Rule),
    Length(usize, usize, Duration),
    Deal(usize, crate::__derive::Deal),
    FinishRules,
}

impl Step {
    #[cfg(feature = "dev")]
    pub(crate) fn profile_rule(&self) -> Option<(usize, Option<usize>, &Rule)> {
        let (scene, phase, rule) = match self {
            Self::Main(scene, phase, rule) | Self::Exit(scene, phase, rule) => {
                (*scene, *phase, rule)
            }
            Self::EnterScene(scene, rule) => (*scene, None, rule),
            Self::EnterPhase(scene, phase, rule) | Self::ExpiryRule(scene, phase, rule) => {
                (*scene, Some(*phase), rule)
            }
            _ => return None,
        };
        Some((scene, phase, rule))
    }

    pub(crate) fn signatures(&self) -> impl Iterator<Item = (&'static str, &Signature)> {
        let (rule, duration) = match self {
            Self::Main(_, _, rule)
            | Self::ExpiryRule(_, _, rule)
            | Self::Exit(_, _, rule)
            | Self::EnterScene(_, rule)
            | Self::EnterPhase(_, _, rule) => (Some(rule), None),
            Self::Length(_, _, Duration::Read(read)) => (None, Some((read.name, &read.signature))),
            Self::Deal(_, deal) => (None, Some((deal.0.name, &deal.0.signature))),
            Self::Spawn(_, _, _, spawn) => (None, Some((spawn.name, &spawn.signature))),
            _ => (None, None),
        };
        let base = rule.map(|rule| (rule.invoke.name, &rule.invoke.signature));
        let conditions = rule.into_iter().flat_map(|rule| {
            rule.conditions
                .iter()
                .map(|condition| (condition.name, &condition.signature))
        });
        base.into_iter().chain(conditions).chain(duration)
    }

    pub(crate) fn scene(&self) -> Option<usize> {
        match self {
            Self::Main(scene, ..)
            | Self::Spawn(scene, ..)
            | Self::Expire(scene, ..)
            | Self::ExpiryRule(scene, ..)
            | Self::Exit(scene, ..)
            | Self::EnterScene(scene, ..)
            | Self::EnterPhase(scene, ..)
            | Self::Length(scene, ..)
            | Self::Deal(scene, ..) => Some(*scene),
            _ => None,
        }
    }
}

impl Program {
    pub(crate) fn plans(&self) -> &[ScenePlan] {
        &self.schedule.scenes
    }

    pub(crate) fn slots(&self) -> &[Slot] {
        &self.schedule.slots
    }

    pub(crate) fn shared_names(&self) -> &Arc<Names> {
        &self.schedule.names
    }
    /// Whether a scene's rules use 3D space, and its own ground.
    #[cfg(not(thrum_flat))]
    pub(crate) fn space3d(&self, scene: usize) -> (bool, crate::level3d::Floor) {
        (
            self.schedule.scenes[scene].space3d,
            self.schedule.scenes[scene].floor.clone(),
        )
    }

    pub(crate) fn has_space3d(&self, scene: usize) -> bool {
        self.schedule.scenes[scene].space3d
    }

    pub(crate) fn level(&self, scene: usize) -> (&Arc<crate::Tileset>, usize) {
        (
            &self.schedule.scenes[scene].tiles,
            self.schedule.scenes[scene].level_limit,
        )
    }

    pub(crate) fn paused_command_reader(
        &self,
        scene: usize,
        phase: Option<usize>,
        kind: TypeId,
    ) -> bool {
        self.schedule.scenes[scene]
            .paused_command_readers
            .iter()
            .any(|&(reader_phase, reader_kind)| {
                reader_kind == kind && (reader_phase.is_none() || reader_phase == phase)
            })
    }

    /// Whether a rule of the scene reads commands of this kind, in whatever phase.
    pub(crate) fn reads_command(&self, scene: usize, kind: TypeId) -> bool {
        self.schedule.scenes[scene].commands.contains(&kind)
    }

    /// Whether the scene moves its 2D bodies, and its 3D ones.
    pub(crate) fn steps(&self, scene: usize) -> [bool; 2] {
        self.schedule.scenes[scene].steps
    }

    pub(crate) fn scene_label(&self, scene: usize) -> &'static str {
        self.schedule
            .scenes
            .get(scene)
            .map_or("unknown", |plan| plan.label)
    }

    pub(crate) fn scene_plans_count(&self) -> usize {
        self.schedule.scenes.len()
    }

    pub(crate) fn scene_resources(&self, scene: usize) -> &[crate::data::value::ValueRef] {
        self.schedule
            .scenes
            .get(scene)
            .map_or(&[], |plan| plan.resources.as_slice())
    }

    pub(crate) fn deals(&self, scene: usize) -> &Arc<[(&'static str, TypeId)]> {
        &self.schedule.scenes[scene].deals
    }

    pub(crate) fn names(&self) -> &Names {
        &self.schedule.names
    }

    pub(crate) fn rate(&self) -> u32 {
        self.schedule.rate
    }

    pub(crate) fn read_scene(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<crate::data::value::ValueRef> {
        let scene = self
            .schedule
            .scenes
            .iter()
            .position(|scene| crate::names::presented(scene.label) == name)
            .ok_or_else(|| Error::invalid(name, "recorded scene is not registered"))?;
        (self.schedule.names.0[scene].portable)(bytes, self.content.as_ref())
            .map_err(|why| Error::invalid(name, why))
    }
}
