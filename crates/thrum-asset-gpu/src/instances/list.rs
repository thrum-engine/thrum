//! What each picture requests, and the per-list exchange with the drawing thread.
//! A device publication keeps resident model indices and matching loans together.

use crate::InstanceStats;
use std::sync::{Arc, Mutex, PoisonError};

/// One model that instances may show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstancedModel {
    /// Manifest name of the model, as [`MeshPlacement::model`](crate::MeshPlacement::model) takes it.
    pub name: String,
    /// The names of its clips. A model without any stands still.
    pub clips: Vec<String>,
    /// Whether it was cooked with gaits, which [`ModelInstances::gaits`](crate::ModelInstances::gaits) then gives.
    pub walks: bool,
    /// The names of its cloths, which [`ModelInstances::garments`](crate::ModelInstances::garments) then gives.
    pub cloths: Vec<String>,
}

/// One copy of a model in the next picture.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ModelInstance {
    /// Index into the models the list was made with.
    pub model: usize,
    /// What this copy is from one picture to the next. No two copies in a list share a key.
    pub key: u64,
    /// Changes when the copy with this key jumps or is a new thing: it then has no motion.
    pub life: u64,
    /// Column-major object-to-world transform. Each axis may have its own scale.
    pub transform: [[f32; 4]; 4],
    /// What it wears.
    pub look: InstanceLook,
    /// The surface shader that draws over that, in a scene that is given
    /// [`SurfaceShaders`](thrum_render::hook::SurfaceShaders).
    pub worn: Option<thrum_render::hook::Worn>,
    /// The pose of a model with clips, or `None` as it rests.
    pub pose: Option<InstancePose>,
    /// The basis its surfaces are lit as if they had, in place of the transform's own: for a copy
    /// squeezed towards the eye, whose faces keep the way they look.
    pub normals: Option<[[f32; 3]; 3]>,
    /// Whether it casts shadows and other surfaces' rays meet it. One drawn in front of the eye
    /// does not: it is not where it seems to be.
    pub casts_shadows: bool,
    /// Player and camera bits that can see this appearance. Its world-space
    /// shadow remains controlled independently by `casts_shadows`.
    pub audience_mask: u8,
    /// Whether it is somebody who carries a lamp, or is worn or held by them. The lamp they stand round
    /// ([`Carrier`](thrum_render::synthetic::Carrier)) shines through it.
    pub of_carrier: bool,
    /// Whether it stands still in the level, and so keeps the rain off what is under it.
    pub stands: bool,
}

/// What one copy of a model wears.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstanceLook {
    /// The model's own materials, their colours multiplied by a linear tint.
    Own([f32; 3]),
    /// One plain material over the whole model, which keeps its relief and its cut-outs.
    Painted {
        /// Linear colour.
        colour: [f32; 3],
        /// Roughness, 0–1.
        roughness: f32,
        /// Metalness, 0–1.
        metalness: f32,
        /// Linear light it gives off, where one is the luminance shown as white.
        glow: [f32; 3],
    },
}

/// A moment of one clip.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceClip {
    /// Index into the model's clips.
    pub clip: usize,
    /// Seconds since the clip began. A looping clip comes round again; another holds its end.
    pub seconds: f32,
    /// Whether the clip starts again at its end.
    pub looping: bool,
}

/// The pose of one copy.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum InstancePose {
    /// The model's own clips play.
    Clips(InstanceClips),
    /// Whoever wrote the list posed it.
    Joints {
        /// The place of its first joint among the joints given with the list. They are in the
        /// skeleton's order, in the model's space.
        first: usize,
        /// How far it goes from the model's origin, where that is further than its clips take it:
        /// somebody who lies, or a cloak that flies.
        reach: f32,
        /// Whether its cloths swing. After its joints come its cloths' points then, those of each
        /// full net in order, as what takes the skin round a point from where it was bound to its
        /// place in the model's space. Otherwise they hang on its joints.
        worn: bool,
    },
}

/// A clip, and the clip it blends out of.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct InstanceClips {
    /// The clip that plays.
    pub to: InstanceClip,
    /// The clip before it, while the two blend.
    pub from: Option<InstanceClip>,
    /// How much of `to` shows, 0–1.
    pub blend: f32,
}

/// The system of a [`Thing::Piece`](thrum_render::pick::Thing::Piece) that is a model copy. Its key
/// is the copy's own, and its part is the model's.
pub const COPIES: &str = "model copies";

/// The models with clips, in the order of their skins.
pub(super) fn moving(models: &[InstancedModel]) -> impl Iterator<Item = (usize, &InstancedModel)> {
    models
        .iter()
        .enumerate()
        .filter(|(_, model)| !model.clips.is_empty())
}

/// The copies of one picture and the joints of those posed by hand.
#[derive(Default)]
pub(super) struct Picture {
    pub(super) copies: Vec<ModelInstance>,
    pub(super) joints: Vec<[[f32; 4]; 4]>,
}

pub(crate) struct Shared {
    list: Mutex<Arc<Picture>>,
    stats: Mutex<InstanceStats>,
    /// The models to hold, by index, in order.
    kept: Mutex<Arc<[usize]>>,
    /// Residency and the loans that refer to it become visible and retire under the same lock.
    publication: Mutex<Option<Publication>>,
    /// The models whose last preparation failed.
    refused: Mutex<Option<Arc<[usize]>>>,
}

struct Publication {
    device: thrum_render::capabilities::DeviceGeneration,
    models: Arc<[usize]>,
    loans: Arc<[Lent]>,
}

impl Shared {
    pub(super) fn publish(
        &self,
        device: thrum_render::capabilities::DeviceGeneration,
        models: Arc<[usize]>,
        loans: Arc<[Lent]>,
    ) {
        let next = Publication {
            device,
            models,
            loans,
        };
        let retired = self.publication().replace(next);
        drop(retired);
    }

    fn publication(&self) -> std::sync::MutexGuard<'_, Option<Publication>> {
        self.publication
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }
}

/// A model without its skeleton as the device holds it, and the materials of its parts.
pub(crate) type Still = (
    Arc<crate::load::gpu::GpuMesh>,
    crate::load::gpu::ResidentModel,
);

/// One resident model, and its gaits and cloths, admitted for its skeleton and its skin.
#[derive(Clone, Default)]
pub(super) struct Lent {
    pub(super) still: Option<Still>,
    pub(super) gaits: Option<Arc<thrum_animation::Locomotion>>,
    pub(super) garments: Vec<Arc<thrum_animation::cloth::Garment>>,
    pub(super) clips: Vec<Arc<thrum_asset::animation::Clip>>,
}

impl Shared {
    pub(super) fn new(all: Arc<[usize]>) -> Self {
        Self {
            list: Mutex::default(),
            stats: Mutex::default(),
            kept: Mutex::new(all),
            publication: Mutex::default(),
            refused: Mutex::default(),
        }
    }

    pub(super) fn picture(&self) -> Arc<Picture> {
        Arc::clone(&self.list.lock().unwrap_or_else(PoisonError::into_inner))
    }

    pub(super) fn set_stats(&self, stats: InstanceStats) {
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner) = stats;
    }

    pub(super) fn loans(&self) -> Option<Arc<[Lent]>> {
        self.publication()
            .as_ref()
            .map(|set| Arc::clone(&set.loans))
    }

    pub(super) fn keep(&self, kept: Arc<[usize]>) {
        *self.kept.lock().unwrap_or_else(PoisonError::into_inner) = kept;
    }

    pub(super) fn kept(&self) -> Arc<[usize]> {
        let kept = self.kept.lock();
        Arc::clone(&kept.unwrap_or_else(PoisonError::into_inner))
    }

    pub(super) fn resident(&self) -> Option<Arc<[usize]>> {
        self.publication()
            .as_ref()
            .map(|set| Arc::clone(&set.models))
    }

    pub(super) fn stuck(&self) -> bool {
        let refused = self.refused.lock();
        let refused = refused.unwrap_or_else(PoisonError::into_inner);
        refused
            .as_ref()
            .is_some_and(|models| *models == self.kept())
    }

    pub(super) fn refuse(&self, models: Option<Arc<[usize]>>) {
        *self.refused.lock().unwrap_or_else(PoisonError::into_inner) = models;
    }

    pub(super) fn retire(&self) {
        let retired = self.publication().take();
        drop(retired);
    }

    pub(super) fn show_posed(
        &self,
        copies: Vec<ModelInstance>,
        joints: Vec<[[f32; 4]; 4]>,
    ) -> (Vec<ModelInstance>, Vec<[[f32; 4]; 4]>) {
        let mut shown = self.list.lock().unwrap_or_else(PoisonError::into_inner);
        let old = std::mem::replace(&mut *shown, Arc::new(Picture { copies, joints }));
        let Picture {
            mut copies,
            mut joints,
        } = Arc::try_unwrap(old).unwrap_or_default();
        copies.clear();
        joints.clear();
        (copies, joints)
    }

    pub(super) fn still(
        &self,
        device: &thrum_render::capabilities::DeviceGeneration,
        model: usize,
    ) -> Option<Still> {
        let publication = self.publication();
        let set = publication.as_ref().filter(|set| set.device == *device)?;
        set.loans.get(model)?.still.clone()
    }

    pub(super) fn stats(&self) -> InstanceStats {
        *self.stats.lock().unwrap_or_else(PoisonError::into_inner)
    }

    pub(super) fn lent(&self, model: usize) -> Option<Lent> {
        self.publication().as_ref()?.loans.get(model).cloned()
    }
}
