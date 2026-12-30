//! Models placed afresh for every picture: any number of copies, each with its own place, look
//! and pose, in one draw for each part of a model.
//!
//! A [`MeshPlacement`] stands where its configuration put it. [`ModelInstances`] is a list that
//! the owner of the scene replaces whenever it likes, and the next frame shows exactly that list.
//! The models themselves load, stream and reload with the rest of the cooked publication.
//!
//! Nothing outside [`ModelInstances::new`] names the code that draws the list, so a program that
//! never makes one links none of it.

use std::sync::Arc;
use thrum_render::contribution::SceneSurface;

use crate::load::resident::ResidentSet;
use crate::{InstanceStats, MeshPlacement, SkinnedPlacement};

mod draw;
pub(crate) mod list;
pub(crate) mod stage;
pub(crate) mod streams;

use list::{InstancedModel, ModelInstance, Shared, Still};
use stage::{BoundInstances, Stage};

type Open = fn(&SceneSurface<'_>, &crate::material::Target) -> Box<dyn Stage>;

/// The list of models one scene shows. Clones share it: keep one to write and give the other to
/// [`crate::CookedConfig::instances`].
#[derive(Clone)]
pub struct ModelInstances {
    models: Arc<[InstancedModel]>,
    shared: Arc<Shared>,
    open: Open,
}

impl std::fmt::Debug for ModelInstances {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ModelInstances")
            .field("models", &self.models)
            .finish_non_exhaustive()
    }
}

impl ModelInstances {
    /// An empty list of copies of `models`.
    ///
    /// ```
    /// use thrum_asset_gpu::{CookedConfig, InstancedModel, ModelInstances};
    ///
    /// let props = ModelInstances::new(vec![InstancedModel {
    ///     name: "props/crate".into(),
    ///     clips: Vec::new(),
    ///     walks: false,
    ///     cloths: Vec::new(),
    /// }]);
    /// let mut config = CookedConfig::new(std::path::PathBuf::from("store"), Vec::new());
    /// config.instances = Some(props.clone());
    /// props.show(Vec::new());
    /// ```
    #[must_use]
    pub fn new(models: Vec<InstancedModel>) -> Self {
        let all = (0..models.len()).collect();
        Self {
            models: models.into(),
            shared: crate::device::share_device(Shared::new(all)),
            open: draw::open,
        }
    }

    /// The models a [`ModelInstance::model`] indexes.
    #[must_use]
    pub fn models(&self) -> &[InstancedModel] {
        &self.models
    }

    /// Hold these models, by index, and give back the memory of the others. A new list holds all
    /// of its models. The models that are wanted and not here load behind the running scene, and
    /// the ones that are here stay while they do.
    pub fn keep(&self, models: impl IntoIterator<Item = usize>) {
        let kept: std::collections::BTreeSet<_> = models
            .into_iter()
            .filter(|model| *model < self.models.len())
            .collect();
        self.shared.keep(kept.into_iter().collect());
    }

    pub(crate) fn kept(&self) -> Arc<[usize]> {
        self.shared.kept()
    }

    /// The models held by the frames submitted now, by index, in order. `None` until the first
    /// publication is drawn on this device.
    #[must_use]
    pub fn resident(&self) -> Option<Arc<[usize]>> {
        self.shared.resident()
    }

    /// Whether the store refused the models that are wanted now. [`crate::CookedStats::errors`]
    /// says why, and a newer publication may mend it.
    #[must_use]
    pub fn stuck(&self) -> bool {
        self.shared.stuck()
    }

    pub(crate) fn refuse(&self, models: Option<Arc<[usize]>>) {
        self.shared.refuse(models);
    }

    pub(crate) fn retire(&self) {
        self.shared.retire();
    }

    /// Show exactly these copies from the next frame on. The list that was shown is returned
    /// empty when nothing holds it any more, to be filled again.
    pub fn show(&self, list: Vec<ModelInstance>) -> Vec<ModelInstance> {
        self.show_posed(list, Vec::new()).0
    }

    /// [`Self::show`], with the joints that [`InstancePose::Joints`] counts from: each a
    /// column-major transform from the joint to the model.
    pub fn show_posed(
        &self,
        copies: Vec<ModelInstance>,
        joints: Vec<[[f32; 4]; 4]>,
    ) -> (Vec<ModelInstance>, Vec<[[f32; 4]; 4]>) {
        self.shared.show_posed(copies, joints)
    }

    /// Lend a single, consistent CPU rig for each walking model in the
    /// current publication. The callback runs outside the residency lock.
    /// No copying of clips, cloth or mesh records on a warm picture.
    pub fn visit_rigs(
        &self,
        mut visit: impl FnMut(
            usize,
            &Arc<thrum_animation::Locomotion>,
            &[Arc<thrum_animation::cloth::Garment>],
            &[Arc<thrum_asset::animation::Clip>],
        ),
    ) {
        let Some(loans) = self.shared.loans() else {
            return;
        };
        for (index, rig) in loans.iter().enumerate() {
            if let Some(gaits) = &rig.gaits {
                visit(index, gaits, &rig.garments, &rig.clips);
            }
        }
    }

    /// The gaits `model` was cooked with, once it is resident. A model saved again brings new
    /// ones, for the skeleton that is then drawn.
    #[must_use]
    pub fn gaits(&self, model: usize) -> Option<Arc<thrum_animation::Locomotion>> {
        self.shared.lent(model)?.gaits
    }

    /// The cloths `model` was cooked with, as [`Self::gaits`] gives its gaits.
    #[must_use]
    pub fn garments(&self, model: usize) -> Vec<Arc<thrum_animation::cloth::Garment>> {
        self.shared.lent(model).map_or_default(|lent| lent.garments)
    }

    /// `model` as it stands at rest, once it is resident. One saved again is another.
    pub(crate) fn still(
        &self,
        device: &thrum_render::capabilities::DeviceGeneration,
        model: usize,
    ) -> Option<Still> {
        self.shared.still(device, model)
    }

    /// Whether these are clones of one list.
    #[must_use]
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.shared, &other.shared)
    }

    /// The clips of `model` in the order of [`InstancedModel::clips`], as [`Self::gaits`] gives its
    /// gaits.
    #[must_use]
    pub fn clips(&self, model: usize) -> Vec<Arc<thrum_asset::animation::Clip>> {
        self.shared.lent(model).map_or_default(|lent| lent.clips)
    }

    /// What the last submitted frame drew.
    #[must_use]
    pub fn stats(&self) -> InstanceStats {
        self.shared.stats()
    }

    /// The placements that make the models resident, still ones and then moving ones.
    pub(crate) fn residents(&self) -> (Vec<MeshPlacement>, Vec<SkinnedPlacement>) {
        let still = |name: String| {
            let mut model = MeshPlacement::model(name);
            model.instanced = true;
            model
        };
        let meshes = self.models.iter().map(|model| still(model.name.clone()));
        let skins = self.moving().map(|(_, model)| {
            let name = &model.name;
            let mut clips = model.clips.iter().map(|clip| format!("{name}#clip.{clip}"));
            let first = clips.next().unwrap_or_default();
            let mut skin = SkinnedPlacement::new(
                still(format!("{name}#skin")),
                format!("{name}#skeleton"),
                first,
            )
            .with_clips(clips);
            skin.gaits = model.walks.then(|| format!("{name}#figure"));
            let cloths = model.cloths.iter();
            skin.cloths = cloths
                .map(|cloth| format!("{name}#cloth.{cloth}"))
                .collect();
            skin
        });
        (meshes.collect(), skins.collect())
    }

    /// The models with clips, in the order of their skins.
    pub(crate) fn moving(&self) -> impl Iterator<Item = (usize, &InstancedModel)> {
        list::moving(&self.models)
    }

    pub(crate) fn bind(
        &self,
        stage: &dyn Stage,
        materials: &crate::draw::bindings::MaterialBindings,
        site: &thrum_render::runtime::PipelineDevice,
        set: &ResidentSet,
    ) -> Box<dyn BoundInstances> {
        stage.bind(materials, site, set, &self.models, &self.shared)
    }

    pub(crate) fn stage(
        &self,
        surface: &SceneSurface<'_>,
        target: &crate::material::Target,
    ) -> Box<dyn Stage> {
        (self.open)(surface, target)
    }
}
