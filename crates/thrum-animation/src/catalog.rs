//! A rig is a property of the cooked bytes. Device replacement must not retime a gait,
//! reopen the store for each model, or temporarily substitute a bind pose.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use thrum_asset::{
    AssetError, ContentHash, Head, ProductKind, Products, Profile, Unavailable,
    animation::{Clip, ClothRig, LocomotionSet, Skeleton, Skin, SkinnedProduct},
};
#[cfg(not(target_arch = "wasm32"))]
use thrum_asset::{AssetStore, Manifest};

use crate::{Locomotion, cloth::Garment};

/// Per-host CPU products. A loader or a reader keeps its own lease on the
/// selected publication, even while the next one is being prepared.
#[derive(Default, Debug)]
pub struct AssetCache {
    current: Mutex<Option<Arc<RigCatalog>>>,
}

impl AssetCache {
    /// A publication may be reused across device generations. A store can be
    /// recreated with the same sequence number, so compare the entire record.
    pub fn publication(&self, head: Head) -> Arc<RigCatalog> {
        let mut current = self
            .current
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(catalog) = &*current
            && catalog.head == head
        {
            return Arc::clone(catalog);
        }
        let catalog = Arc::new(RigCatalog {
            head,
            #[cfg(not(target_arch = "wasm32"))]
            manifest: Mutex::default(),
            rigs: Mutex::default(),
        });
        *current = Some(Arc::clone(&catalog));
        catalog
    }
}

/// The CPU contents of a single publication. Only loading takes a lock.
/// Animation and device staging retain the immutable rigs they use.
#[derive(Debug)]
pub struct RigCatalog {
    head: Head,
    #[cfg(not(target_arch = "wasm32"))]
    manifest: Mutex<Option<Arc<Manifest>>>,
    rigs: Mutex<HashMap<RigKey, Arc<Rig>>>,
}

impl RigCatalog {
    /// Map and validate once, even when separate screens ask concurrently.
    ///
    /// # Errors
    /// The manifest is unavailable or invalid. Refusals are never cached.
    #[cfg(not(target_arch = "wasm32"))]
    pub fn manifest(&self, store: &AssetStore) -> Result<Arc<Manifest>, AssetError> {
        let mut loaded = self
            .manifest
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(manifest) = &*loaded {
            return Ok(Arc::clone(manifest));
        }
        let manifest = Arc::new(store.load_manifest(&self.head)?);
        *loaded = Some(Arc::clone(&manifest));
        Ok(manifest)
    }

    /// The same admitted clips, cloth rigs and locomotion for CPU and GPU consumers.
    ///
    /// # Errors
    /// A required product is missing, malformed or bound to a different skeleton.
    pub fn rig(&self, source: Products<'_>, key: &RigKey) -> Result<Arc<Rig>, AssetError> {
        let mut rigs = self
            .rigs
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Some(rig) = rigs.get(key) {
            return Ok(Arc::clone(rig));
        }
        let rig = Arc::new(Rig::open(source, key)?);
        rigs.insert(key.clone(), Arc::clone(&rig));
        Ok(rig)
    }
}

/// Every binding a rig consumes, in authored order. The boundaries matter:
/// a list of clips cannot alias a different combination of cloth and gaits.
#[derive(Clone, Debug, Eq, Hash, PartialEq)]
pub struct RigKey {
    skeleton: ContentHash,
    skin: ContentHash,
    clips: Vec<ContentHash>,
    gaits: Option<ContentHash>,
    cloths: Vec<ContentHash>,
}

impl RigKey {
    /// Resolve all the product names against a single immutable publication.
    ///
    /// # Errors
    /// A required name has no portable product or refers to another product family.
    pub fn resolve<'a>(
        source: Products<'_>,
        skeleton: &str,
        skin: &str,
        clips: impl Iterator<Item = &'a str>,
        gaits: Option<&str>,
        cloths: impl Iterator<Item = &'a str>,
    ) -> Result<Self, AssetError> {
        let hash = |name: &str, kind| {
            let portable = &[Profile::Portable];
            let entry = source.resolve(name, portable).ok_or_else(|| {
                AssetError::Unavailable(Unavailable {
                    reader: "cooked skin",
                    name: name.to_owned(),
                    attempts: portable.to_vec(),
                })
            })?;
            if entry.kind != kind {
                return Err(AssetError::Io(std::io::Error::other(format!(
                    "cooked skin {name}: expected {kind:?}, found {:?}",
                    entry.kind
                ))));
            }
            Ok(entry.product)
        };
        Ok(Self {
            skeleton: hash(skeleton, ProductKind::Skeleton)?,
            skin: hash(skin, ProductKind::Skin)?,
            clips: clips
                .map(|name| hash(name, ProductKind::AnimationClip))
                .collect::<Result<_, _>>()?,
            gaits: gaits
                .map(|name| hash(name, ProductKind::LocomotionSet))
                .transpose()?,
            cloths: cloths
                .map(|name| hash(name, ProductKind::ClothRig))
                .collect::<Result<_, _>>()?,
        })
    }

    /// The skin, for the material lookup at upload.
    pub fn skin(&self) -> ContentHash {
        self.skin
    }
}

/// Validated CPU data for one rig, independent of buffers, textures and device generation.
#[derive(Debug)]
pub struct Rig {
    product: Arc<SkinnedProduct>,
    locomotion: Option<Arc<Locomotion>>,
    garments: Vec<Arc<Garment>>,
}

impl Rig {
    fn open(source: Products<'_>, key: &RigKey) -> Result<Self, AssetError> {
        let skeleton = Skeleton::open(source.map(&key.skeleton)?)?;
        let skin = Skin::open(source.map(&key.skin)?)?;
        let clips = key.clips.iter().map(|clip| Clip::open(source.map(clip)?));
        let garments = key
            .cloths
            .iter()
            .map(|cloth| {
                let rig = ClothRig::open(source.map(cloth)?)?;
                Garment::new(rig, &skeleton, &skin).map(Arc::new)
            })
            .collect::<Result<_, _>>()?;
        let locomotion = key
            .gaits
            .as_ref()
            .map(|gaits| {
                let set = Arc::new(LocomotionSet::open(source.map(gaits)?)?);
                Locomotion::new(set, &skeleton).map(Arc::new)
            })
            .transpose()?;
        let product = SkinnedProduct::with_clips(skeleton, skin, clips.collect::<Result<_, _>>()?)?;
        Ok(Self {
            product: Arc::new(product),
            locomotion,
            garments,
        })
    }

    /// Bound skin, skeleton and clips, in the order the model declares them.
    pub fn product(&self) -> &Arc<SkinnedProduct> {
        &self.product
    }

    /// Validated locomotion for a walking model.
    pub fn locomotion(&self) -> Option<&Arc<Locomotion>> {
        self.locomotion.as_ref()
    }

    /// Admitted garments with the model's skin binding.
    pub fn garments(&self) -> &[Arc<Garment>] {
        &self.garments
    }
}
