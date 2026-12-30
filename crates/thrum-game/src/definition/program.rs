//! Static program data. The caller supplies one immutable schedule, its
//! tile declarations and callbacks. No runtime permits or scratch live here.
use super::column::Column;
use crate::{
    prefab::Catalog,
    rule::{RuleNames, access::Signature},
};
use std::{any::TypeId, sync::Arc};
use thrum_core::sim::AccessMode;

pub(crate) struct Program<S> {
    pub(crate) epoch: crate::ids::Epoch,
    pub(crate) schedule: S,
    pub(crate) columns: Vec<Column>,
    pub(crate) rule_names: RuleNames,
    pub(crate) prefabs: Arc<Catalog>,
    #[cfg(feature = "dev")]
    pub(crate) layers: crate::ids::layer::LayerNames,
    pub(crate) content: Arc<crate::content::Catalog>,
    pub(crate) shared_settings: crate::settings::SharedGroups,
    pub(crate) save_decoders: super::restore::Decoders,
    #[cfg(feature = "multiplayer")]
    pub(crate) continue_scene: Option<super::lobby::Selector>,
    #[cfg(feature = "multiplayer")]
    pub(crate) lobby_setup: Option<super::lobby::SetupWire>,
    #[cfg(feature = "multiplayer")]
    pub(crate) profiles: Vec<super::profile::Spec>,
    pub(crate) image_readers: crate::data::image::ValueReaders,
    pub(crate) command_readers: crate::input::command::CommandReaders,
    pub(crate) input: crate::input::frame::Maps,
    #[cfg(all(
        feature = "dev",
        thrum_play,
        any(target_os = "macos", target_arch = "wasm32")
    ))]
    pub(crate) library_set: usize,
}

pub(crate) struct ScenePlan<T> {
    pub(crate) space_cell: Option<crate::CellSize>,
    /// A rule reads colliders in space or edits a 3D level.
    pub(crate) space3d: bool,
    #[cfg(not(thrum_flat))]
    pub(crate) floor: crate::level3d::Floor,
    pub(crate) tiles: Arc<T>,
    pub(crate) level_limit: usize,
    pub(crate) label: &'static str,
    pub(crate) resources: Vec<crate::data::value::ValueRef>,
    pub(crate) first_phase: Option<usize>,
    pub(crate) signatures: Vec<(&'static str, Signature)>,
    pub(crate) controls: Vec<(Option<usize>, &'static str, Signature)>,
    pub(crate) away: crate::Away,
    pub(crate) accepts: Vec<TypeId>,
    pub(crate) deals: Arc<[crate::input::offer::RegisteredDeal]>,
    pub(crate) paused_command_readers: Vec<(Option<usize>, TypeId)>,
    /// Every kind of command that some rule of the scene reads.
    pub(crate) commands: Vec<TypeId>,
    /// Whether the scene names the 2D step and the 3D one.
    pub(crate) steps: [bool; 2],
}

pub(crate) struct Slot<R> {
    pub(crate) step: Arc<R>,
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
