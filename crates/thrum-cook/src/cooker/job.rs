//! One product request and the rules for grouping compatible preparations.
use std::path::{Path, PathBuf};
use std::sync::Arc;

use thrum_asset::{ContentHash, ProductKind, Profile};

use crate::{material::Model, soil};

/// One cook job: produce `profile`'s product for an asset from these inputs.
pub(super) struct Job {
    pub(super) name: String,
    pub(super) kind: ProductKind,
    pub(super) profile: Profile,
    pub(super) key: ContentHash,
    pub(super) source: PathBuf,
    /// Relative input paths and the hashes the key was built from.
    pub(super) inputs: Vec<(PathBuf, ContentHash)>,
    /// The glTF model behind a mesh, a head or one of a model's maps.
    pub(super) model: Option<ModelJob>,
    /// Which picture of a soil, whose source is a folder of them.
    pub(super) soil: Option<soil::Part>,
}

/// What a job takes from a glTF model.
#[derive(Clone)]
pub(super) struct ModelJob {
    pub(super) model: Arc<Model>,
    pub(super) part: ModelPart,
}

/// One product of a glTF model.
#[derive(Clone, Copy, PartialEq)]
pub(super) enum ModelPart {
    /// Its still mesh, or everything a head cooks to.
    Geometry,
    /// Its skeleton or its skin.
    Rig,
    /// The clip at this index of [`Model::clips`].
    Clip(usize),
    /// The cloth at this index of [`Model::cloths`].
    Cloth(usize),
    /// The map at this index of [`Model::maps`].
    Map(usize),
    /// The model at this index of a level's.
    Piece(usize),
}

impl Job {
    /// Only profiles of the same preparation can share the result. A soil folder
    /// shares its height decode, then prepares its two different maps separately.
    pub(super) fn batch(&self) -> (&Path, usize, bool) {
        let part = self.model.as_ref().map(|model| model.part);
        let group = match part {
            None | Some(ModelPart::Geometry) => 0,
            Some(
                ModelPart::Rig | ModelPart::Clip(_) | ModelPart::Cloth(_) | ModelPart::Piece(_),
            ) => 1,
            Some(ModelPart::Map(map)) => 2 + map,
        };
        (&self.source, group, self.soil.is_some())
    }

    /// The name of the file it is a product of, which its maps' names begin with.
    pub(super) fn owner(&self) -> &str {
        match &self.model {
            Some(ModelJob {
                part: ModelPart::Piece(_),
                ..
            }) => self.name.split('#').next().unwrap_or(&self.name),
            _ => &self.name,
        }
    }

    /// Whether this job shares a preparation with a table that names at least one of its model's maps.
    pub(super) fn names_maps(&self) -> bool {
        self.model
            .as_ref()
            .is_some_and(|job| !matches!(job.part, ModelPart::Map(_)) && !job.model.maps.is_empty())
    }
}
