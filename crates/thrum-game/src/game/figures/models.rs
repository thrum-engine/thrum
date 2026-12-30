//! Gaits, clips and garments declared by the installed catalog. Shared
//! inputs have no reference to the current viewer or its posed bodies.
use super::cloths;
use crate::game::assets::Assets;
use std::collections::{BTreeMap, BTreeSet};
/// What the asset catalog says of its models as figures.
#[derive(Default)]
pub(super) struct Models {
    pub(super) tailor: Option<cloths::Make>,
    /// Each model by its identity: its name, or why it cannot walk.
    pub(super) known: BTreeMap<u128, Result<String, String>>,
    /// The cloths of those that have some.
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) cloths: BTreeMap<u128, Vec<String>>,
    /// The clips of those that walk, by their names and identities.
    pub(super) clips: BTreeMap<u128, Vec<(String, u128)>>,
    /// The identities of those clips, and of the stances and the places on the body.
    pub(super) own: BTreeMap<u128, BTreeSet<u128>>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) store: Option<std::path::PathBuf>,
    #[cfg(not(target_arch = "wasm32"))]
    pub(super) cache: std::sync::Arc<thrum_animation::AssetCache>,
}

impl Models {
    pub(super) fn new(assets: &Assets, tailor: Option<cloths::Make>) -> Self {
        let known = assets.models.iter().map(|model| {
            let walks = match &model.no_figure {
                None => Ok(model.name.clone()),
                Some(why) => Err(why.clone()),
            };
            (model.id, walks)
        });
        #[cfg(not(target_arch = "wasm32"))]
        let cloths = assets
            .models
            .iter()
            .filter(|model| !model.cloths.is_empty());
        let walks = assets.models.iter().filter(|own| own.no_figure.is_none());
        let clips = walks.map(|model| {
            let clips = model.clips.iter();
            let clips = clips.map(|clip| (clip.name.clone(), clip.id));
            (model.id, clips.collect())
        });
        let walks = assets.models.iter().filter(|own| own.no_figure.is_none());
        let own = walks.map(|model| {
            let all = model.clips.iter().chain(&model.parts);
            (model.id, all.map(|own| own.id).collect())
        });
        Self {
            tailor,
            known: known.collect(),
            clips: clips.collect(),
            own: own.collect(),
            #[cfg(not(target_arch = "wasm32"))]
            cloths: cloths
                .map(|model| (model.id, model.cloths.clone()))
                .collect(),
            #[cfg(not(target_arch = "wasm32"))]
            store: assets.store.clone(),
            #[cfg(not(target_arch = "wasm32"))]
            cache: std::sync::Arc::clone(&assets.cache),
        }
    }
}
