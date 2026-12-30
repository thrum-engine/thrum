//! The products of one sweep. Map outcomes determine which geometry can be published.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;

use thrum_asset::{ContentHash, ProductKind, Profile};

use super::job::{Job, ModelJob, ModelPart};
use crate::{CookError, material::Model};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Product {
    pub(super) hash: ContentHash,
    pub(super) len: u64,
}

type Binding = (String, Profile);

pub(super) type Products = BTreeMap<Binding, (ProductKind, Product)>;

/// What the jobs of one cycle have produced so far.
#[derive(Default)]
pub(super) struct Round {
    pub(super) products: Products,
    pub(super) failed: Vec<(String, String)>,
    pub(super) refused: BTreeMap<Binding, String>,
    pub(super) failed_sheets: HashSet<String>,
    /// Failures that the next sweep may mend without an edit, by asset.
    pub(super) unsettled: HashSet<String>,
}

impl Round {
    /// Record the failure of `job`, which the next sweep may mend when `unsettled`.
    pub(super) fn fail(&mut self, job: &Job, error: &CookError, unsettled: bool) {
        self.failed.push((job.name.clone(), error.to_string()));
        if unsettled {
            self.unsettled.insert(job.name.clone());
        }
        if job.kind == ProductKind::SpriteSheet {
            self.failed_sheets.insert(job.name.clone());
        }
    }

    /// Fit each `geometry` job to the maps this round settled, so that no published model names a map
    /// its publication lacks: one that would keep every other model from drawing too.
    ///
    /// A map that failed keeps its last good product and stays a failure. One that never had a
    /// product is left out of the model and becomes a note. When the next sweep may mend it, the
    /// model waits for that instead.
    pub(super) fn settle_maps(
        &mut self,
        geometry: Vec<Job>,
        profiles: &[Profile],
        kept: &Products,
    ) -> Vec<Job> {
        // Every product of a head shares its model, and its maps are named after the skin.
        let mut settled = HashMap::<PathBuf, Result<Arc<Model>, String>>::new();
        for job in &geometry {
            let Some(ModelJob {
                model,
                part: ModelPart::Geometry | ModelPart::Piece(_),
            }) = &job.model
            else {
                continue;
            };
            if !matches!(job.kind, ProductKind::Mesh | ProductKind::Skin) {
                continue;
            }
            let owner = job.owner();
            let lost = self.lost_maps(owner, model, profiles, kept);
            if lost.is_empty() {
                continue;
            }
            let waits = lost
                .iter()
                .find(|(name, _)| self.unsettled.contains(&format!("{owner}{name}")));
            let outcome = if let Some((name, reason)) = waits {
                Err(format!("its map {name} is not ready: {reason}"))
            } else {
                self.failed.retain(|(name, _)| {
                    !name
                        .strip_prefix(owner)
                        .is_some_and(|map| lost.contains_key(map))
                });
                Ok(Arc::new(model.without(|map| lost.get(&map.name).cloned())))
            };
            settled.insert(job.source.clone(), outcome);
        }
        geometry
            .into_iter()
            .filter_map(|mut job| match settled.get(&job.source) {
                None => Some(job),
                Some(Ok(model)) => {
                    job.key = model.geometry_key(job.key);
                    if let Some(job) = &mut job.model {
                        job.model = Arc::clone(model);
                    }
                    Some(job)
                }
                Some(Err(reason)) => {
                    self.failed.push((job.name, reason.clone()));
                    None
                }
            })
            .collect()
    }

    /// The maps of the model published as `name` that this cycle will publish for no profile,
    /// each with the reason.
    fn lost_maps(
        &self,
        name: &str,
        model: &Model,
        profiles: &[Profile],
        kept: &Products,
    ) -> BTreeMap<String, String> {
        let mut lost = BTreeMap::new();
        for map in &model.maps {
            let mut refusal = None;
            let published = profiles.iter().any(|&profile| {
                let binding = (format!("{name}{}", map.name), profile);
                refusal = refusal.or(self.refused.get(&binding));
                self.products.contains_key(&binding)
                    || kept.contains_key(&binding) && !self.refused.contains_key(&binding)
            });
            if published {
                continue;
            }
            let failure = self
                .failed
                .iter()
                .find(|(failed, _)| failed.strip_prefix(name) == Some(&map.name))
                .map(|(_, reason)| reason);
            let reason = failure.or(refusal).map_or("", String::as_str);
            let files: Vec<_> = map.files().map(|file| file.display().to_string()).collect();
            let image = if files.is_empty() {
                "its image".to_owned()
            } else {
                format!("its image {}", files.join(" or "))
            };
            lost.insert(
                map.name.clone(),
                format!("{image} cannot be used: {reason}"),
            );
        }
        lost
    }
}
