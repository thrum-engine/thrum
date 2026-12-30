//! Planning a glTF model: its geometry waits on its buffers, and each of its maps is a texture job.

use std::collections::{BTreeMap, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use thrum_asset::{ContentHash, ProductKind, Profile};

use super::identity::action_key;
use super::job::{Job, ModelJob, ModelPart};
use crate::CookError;
use crate::document::guarded;
use crate::material::{Map, Model};
use crate::texture::Quality;

/// The name of the model whose rig or map is published as `name`.
pub(super) fn plain_name(name: &str) -> String {
    name.split('#').next().unwrap_or(name).to_owned()
}

/// The geometry in a level outline was read from the external buffers,
/// even on a later pass which can reuse every cooked mesh.
struct CachedModel {
    source: ContentHash,
    inputs: Vec<(PathBuf, ContentHash)>,
    model: Arc<Model>,
}

impl CachedModel {
    fn matches(&self, source: ContentHash, files: &BTreeMap<PathBuf, ContentHash>) -> bool {
        self.source == source
            && self
                .inputs
                .iter()
                .all(|(path, hash)| files.get(path) == Some(hash))
    }
}

/// Verified imports retained between sweeps, one per source.
#[derive(Default)]
pub(super) struct Cache {
    entries: HashMap<PathBuf, CachedModel>,
}

impl Cache {
    pub(super) fn retain(&mut self, files: &BTreeMap<PathBuf, ContentHash>) {
        self.entries.retain(|path, _| files.contains_key(path));
    }

    /// The model at `path`, whose bytes have `hash`, without the maps whose images are missing.
    /// Its buffers are added to `inputs`.
    pub(super) fn read(
        &mut self,
        root: &Path,
        path: &Path,
        hash: ContentHash,
        files: &BTreeMap<PathBuf, ContentHash>,
        inputs: &mut Vec<(PathBuf, ContentHash)>,
    ) -> Result<Arc<Model>, CookError> {
        // What the model borrows and is told is read with it.
        let mut read = Vec::new();
        read.extend_from_slice(hash.as_bytes());
        let told = crate::figure::file::path(path);
        if let Some(hash) = files.get(&told) {
            read.extend_from_slice(hash.as_bytes());
            for motion in crate::figure::file::motions(root, std::iter::once(&*told)) {
                let hash = files.get(&motion).map(ContentHash::as_bytes);
                read.extend_from_slice(hash.unwrap_or(&[0; 32]));
            }
        }
        let source = ContentHash::of(&read);
        let cached = if let Some(cached) = self
            .entries
            .get(path)
            .filter(|entry| entry.matches(source, files))
        {
            cached
        } else {
            let bytes = crate::fs::read(root.join(path))?;
            if ContentHash::of(&bytes) != hash {
                return Err(CookError::SourceChanged);
            }
            let model = Arc::new(guarded(|| {
                crate::material::import::read(root, path, &bytes)
            })?);
            let mut used = Vec::with_capacity(model.buffers.len());
            for buffer in &model.buffers {
                let hash = files.get(buffer).ok_or_else(|| {
                    CookError::Source(format!("missing glTF buffer {}", buffer.display()))
                })?;
                // A piece's cache hit can skip import entirely. Check the level's
                // sources here before trusting the new outline or its piece keys.
                if model.level.is_some()
                    && ContentHash::of(&crate::fs::read(root.join(buffer))?) != *hash
                {
                    return Err(CookError::SourceChanged);
                }
                used.push((buffer.clone(), *hash));
            }
            self.entries.insert(
                path.to_path_buf(),
                CachedModel {
                    source,
                    inputs: used,
                    model,
                },
            );
            self.entries.get(path).expect("model just installed")
        };
        inputs.extend_from_slice(&cached.inputs);
        let model = Arc::clone(&cached.model);
        if model
            .maps
            .iter()
            .flat_map(Map::files)
            .all(|file| files.contains_key(file))
        {
            return Ok(model);
        }
        Ok(Arc::new(model.without(|map| {
            let file = map.files().find(|file| !files.contains_key(*file))?;
            Some(format!("its image {} is missing", file.display()))
        })))
    }
}

/// The source and output formats selected for this model.
pub(super) struct Plan<'a> {
    pub(super) source: &'a Path,
    pub(super) profiles: &'a [Profile],
    pub(super) quality: Quality,
}

impl Plan<'_> {
    /// One texture job for each map and profile of the model published as `name`.
    pub(super) fn plan_maps(
        &self,
        name: &str,
        path: &Path,
        model: &Arc<Model>,
        files: &BTreeMap<PathBuf, ContentHash>,
        inputs: &[(PathBuf, ContentHash)],
        jobs: &mut Vec<Job>,
    ) {
        for (index, map) in model.maps.iter().enumerate() {
            let Some(identity) = map.identity(files) else {
                continue;
            };
            let mut inputs = inputs.to_vec();
            inputs.extend(
                map.files()
                    .filter_map(|file| Some((file.clone(), *files.get(file)?))),
            );
            for &profile in self.profiles {
                // The encoded image decides the product, whichever model holds it.
                let key = action_key(
                    ProductKind::Texture,
                    profile,
                    self.quality,
                    map.role.linear(),
                    &[(PathBuf::from("model map"), identity)],
                );
                jobs.push(Job {
                    name: format!("{name}{}", map.name),
                    kind: ProductKind::Texture,
                    profile,
                    key,
                    source: self.source.join(path),
                    inputs: inputs.clone(),
                    model: Some(ModelJob {
                        model: Arc::clone(model),
                        part: ModelPart::Map(index),
                    }),
                    soil: None,
                });
            }
        }
    }

    /// One mesh job for each model that the level published as `name` draws. The geometry and what it
    /// wears decide the product, so a level saved with a house moved cooks nothing again.
    pub(super) fn plan_level(
        &self,
        name: &str,
        path: &Path,
        model: &Arc<Model>,
        inputs: &[(PathBuf, ContentHash)],
        jobs: &mut Vec<Job>,
    ) {
        let pieces = model.level.iter().flat_map(|level| level.pieces.iter());
        for (index, piece) in pieces.enumerate().filter(|(_, piece)| piece.drawn) {
            let key = action_key(
                ProductKind::Mesh,
                Profile::Portable,
                self.quality,
                false,
                &[(PathBuf::from("level model"), piece.print)],
            );
            jobs.push(Job {
                name: format!("{name}#{}", piece.name),
                kind: ProductKind::Mesh,
                profile: Profile::Portable,
                key: model.geometry_key(key),
                source: self.source.join(path),
                inputs: inputs.to_vec(),
                model: Some(ModelJob {
                    model: Arc::clone(model),
                    part: ModelPart::Piece(index),
                }),
                soil: None,
            });
        }
    }

    /// The jobs of a model that has clips: `<name>#skeleton`, `<name>#skin`, one
    /// `<name>#clip.<clip>` for each, `<name>#figure` when they are named for walking and one
    /// `<name>#cloth.<mesh>` for each mesh named for cloth on such a model. They publish together,
    /// so their names are returned.
    pub(super) fn plan_rig(
        &self,
        name: &str,
        path: &Path,
        model: &Arc<Model>,
        inputs: &[(PathBuf, ContentHash)],
        jobs: &mut Vec<Job>,
    ) -> Option<Vec<String>> {
        if model.clips.is_empty() {
            return None;
        }
        let walks = crate::figure::lacks(&model.clip_names(), model.figure.as_ref()).is_none();
        let cloths = if walks { &model.cloths[..] } else { &[] };
        let parts = [
            (
                "#skeleton".to_owned(),
                ProductKind::Skeleton,
                ModelPart::Rig,
            ),
            ("#skin".to_owned(), ProductKind::Skin, ModelPart::Rig),
        ]
        .into_iter()
        .chain(model.clips.iter().enumerate().map(|(index, clip)| {
            (
                format!("#clip.{}", clip.name),
                ProductKind::AnimationClip,
                ModelPart::Clip(index),
            )
        }))
        .chain(walks.then(|| {
            (
                "#figure".to_owned(),
                ProductKind::LocomotionSet,
                ModelPart::Rig,
            )
        }))
        .chain(cloths.iter().enumerate().map(|(index, cloth)| {
            (
                format!("#cloth.{cloth}"),
                ProductKind::ClothRig,
                ModelPart::Cloth(index),
            )
        }));
        let quality = self.quality;
        let mut family = Vec::with_capacity(3 + model.clips.len());
        for (suffix, kind, part) in parts {
            let mut inputs = inputs.to_vec();
            // Which clip this is decides the product as much as the file does.
            let mut which = format!("rig {}{suffix}", crate::rig::VERSION);
            if kind == ProductKind::LocomotionSet {
                which = format!("{which} {}", crate::figure::VERSION);
            }
            if kind == ProductKind::ClothRig {
                let gaits = crate::figure::VERSION;
                which = format!("{which} {gaits} {}", crate::cloth::VERSION);
            }
            let which = PathBuf::from(which);
            inputs.push((which, inputs[0].1));
            let key = action_key(kind, Profile::Portable, quality, false, &inputs);
            inputs.pop();
            let name = format!("{name}{suffix}");
            family.push(name.clone());
            jobs.push(Job {
                name,
                kind,
                profile: Profile::Portable,
                key: model.geometry_key(key),
                source: self.source.join(path),
                inputs,
                model: Some(ModelJob {
                    model: Arc::clone(model),
                    part,
                }),
                soil: None,
            });
        }
        Some(family)
    }
}
