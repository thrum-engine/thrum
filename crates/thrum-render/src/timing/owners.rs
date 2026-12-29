//! The systems whose work one timed pass records: a bounded set of system names taken from the
//! pass's declaration, kept with the pass's timing slot through completion. A pass whose
//! declaration names no system, or more systems than the bound, carries an unknown participant;
//! a reader charges its time to no system rather than guessing one from its name or bucket.

pub(crate) use crate::pass_key::attribution::FusedPassRole;
pub use crate::pass_key::attribution::{
    INTERFACE_SYSTEM, MAX_PASS_OWNERS, PassOwners, RENDERER_SYSTEM, SKY_SYSTEM, SPRITES_SYSTEM,
    TimingCategory,
};

/// A pass is charged to its recorded participants when supplied, or to the
/// participants declared by its key and the prepared scene.
#[derive(Clone, Copy)]
pub(crate) enum Attribution<'a> {
    Declared(Option<crate::pass_key::PassKey>),
    Recorded(&'a PassOwners),
}

use std::sync::Arc;

/// A contributed pass, as the renderer asks its contribution who recorded it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ContributedPass {
    /// The contribution's draws fused into the forward opaque pass.
    Opaque,
    /// The contribution's casters fused into the Sun shadow and horizon-height passes.
    Shadow,
    /// The contribution's draws fused into the ambient receiver raster pass.
    AmbientReceiver,
    /// The contribution's draws fused into a secondary view's opaque pass.
    SecondaryOpaque,
    /// The contribution's casters fused into a secondary view's Sun shadow pass.
    SecondaryShadow,
    /// The `contribution upload` copy pass.
    Upload,
    /// The `contribution compute` pass.
    Compute,
    /// One simulate pass of its effect graph, by index.
    Effect(usize),
    /// One pass after opaque of its effect graph, by index.
    AfterOpaque(usize),
}

/// Scene-level non-contribution participants present in a prepared graph.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct ScenePassContext {
    /// Whether the renderer's own synthetic instances or bucket route draw in this scene.
    pub(crate) has_synthetic_geometry: bool,
    /// Whether the atmosphere draws inline inside `PassKey::Opaque`.
    pub(crate) has_inline_sky: bool,
}

/// The owners of every pass a contribution adds to, or fuses into, a scene's graph, taken once
/// when its effect graph is prepared. Stored behind an optional `Arc` so cloning is `O(1)` and
/// empty scenes keep `ContributionOwners` at pointer size.
#[derive(Clone, Debug, Default)]
pub(crate) struct ContributionOwners(Option<Arc<ContributionOwnersInner>>);

#[derive(Debug)]
struct ContributionOwnersInner {
    opaque: Option<PassOwners>,
    shadow: Option<PassOwners>,
    ambient_receiver: Option<PassOwners>,
    secondary_opaque: Option<PassOwners>,
    secondary_shadow: Option<PassOwners>,
    upload: Option<PassOwners>,
    compute: Option<PassOwners>,
    effects: Vec<PassOwners>,
    after_opaque: Vec<PassOwners>,
}

impl ContributionOwners {
    /// Resolve labels in declaration order while the contributing graph is available.
    pub(crate) fn collect(
        secondary: bool,
        effects: usize,
        after_opaque: usize,
        labels: impl Fn(ContributedPass) -> PassOwners,
    ) -> Self {
        let non_empty = |owners: PassOwners| (!owners.is_empty()).then_some(owners);
        Self(Some(Arc::new(ContributionOwnersInner {
            opaque: non_empty(labels(ContributedPass::Opaque)),
            shadow: non_empty(labels(ContributedPass::Shadow)),
            ambient_receiver: non_empty(labels(ContributedPass::AmbientReceiver)),
            secondary_opaque: secondary
                .then(|| labels(ContributedPass::SecondaryOpaque))
                .and_then(non_empty),
            secondary_shadow: secondary
                .then(|| labels(ContributedPass::SecondaryShadow))
                .and_then(non_empty),
            upload: Some(labels(ContributedPass::Upload)),
            compute: Some(labels(ContributedPass::Compute)),
            effects: (0..effects)
                .map(|index| labels(ContributedPass::Effect(index)))
                .collect(),
            after_opaque: (0..after_opaque)
                .map(|index| labels(ContributedPass::AfterOpaque(index)))
                .collect(),
        })))
    }

    /// Member-local indices belong to the candidate until it is installed.
    /// Flatten the candidate labels in graph order, including nested groups.
    /// Asking the live table to route these indices can attribute a new
    /// feature's first compute pass to its old neighbour.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn combined(
        mut self,
        prepared: impl IntoIterator<Item = (bool, bool, Self)>,
    ) -> Self {
        let Some(inner) = self.0.as_mut().and_then(Arc::get_mut) else {
            unreachable!("fresh ownership table")
        };
        let mut upload = PassOwners::none();
        let mut compute = PassOwners::none();
        for (uploads, computes, member) in prepared {
            let item = member
                .0
                .as_deref()
                .expect("prepared feature declares its owners");
            if uploads && let Some(part) = &item.upload {
                upload = upload.union(part);
            }
            if computes && let Some(part) = &item.compute {
                compute = compute.union(part);
            }
            inner.effects.extend_from_slice(&item.effects);
            inner.after_opaque.extend_from_slice(&item.after_opaque);
        }
        inner.upload = Some(upload);
        inner.compute = Some(compute);
        self
    }

    /// The owners of a declared pass: its contribution's for a contributed pass, the actual
    /// participating systems for a fused draw, and `declared` otherwise.
    pub(crate) fn resolve(
        &self,
        key: crate::pass_key::PassKey,
        declared: &PassOwners,
        scene: ScenePassContext,
    ) -> PassOwners {
        if let Some(inner) = self.0.as_deref()
            && let Some(owners) = inner.contributed(key)
        {
            return owners;
        }
        // The identity continuation records contributed draws alone.
        let scene = if key == crate::pass_key::PassKey::ForwardIdentity {
            ScenePassContext::default()
        } else {
            scene
        };
        if let Some(role) = key.fused_role() {
            return self.resolve_fused(
                role,
                scene.has_synthetic_geometry,
                scene.has_inline_sky,
                true,
            );
        }
        declared.clone()
    }

    /// Whether both are the same prepared set, compared without reading the names.
    fn same_storage(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Some(left), Some(right)) => Arc::ptr_eq(left, right),
            (None, None) => true,
            _ => false,
        }
    }

    /// Resolve a fused pass from its actual active participants in one frame or declaration.
    pub(crate) fn resolve_fused(
        &self,
        role: FusedPassRole,
        has_synthetic: bool,
        has_inline_sky: bool,
        has_contribution: bool,
    ) -> PassOwners {
        let contrib = if has_contribution {
            self.0.as_deref().and_then(|inner| match role {
                FusedPassRole::Opaque => inner.opaque.as_ref(),
                FusedPassRole::Shadow => inner.shadow.as_ref(),
                FusedPassRole::AmbientReceiver => inner.ambient_receiver.as_ref(),
                FusedPassRole::SecondaryOpaque => inner.secondary_opaque.as_ref(),
                FusedPassRole::SecondaryShadow => inner.secondary_shadow.as_ref(),
            })
        } else {
            None
        };
        Self::combine_fused(role, has_synthetic, has_inline_sky, contrib)
    }

    /// Resolve a fused pass using a live per-frame contributor owner set (for example shadow
    /// passes filtered to members whose `shadow_bounds()` is `Some` on this frame).
    pub(crate) fn resolve_fused_live(
        role: FusedPassRole,
        has_synthetic: bool,
        has_inline_sky: bool,
        live_contrib: Option<&PassOwners>,
    ) -> PassOwners {
        let contrib = live_contrib.filter(|owners| !owners.is_empty());
        Self::combine_fused(role, has_synthetic, has_inline_sky, contrib)
    }

    fn combine_fused(
        role: FusedPassRole,
        has_synthetic: bool,
        has_inline_sky: bool,
        contrib: Option<&PassOwners>,
    ) -> PassOwners {
        let mut participants = PassOwners::none();
        if has_synthetic {
            participants = participants.union(&PassOwners::system(RENDERER_SYSTEM));
        }
        if role == FusedPassRole::Opaque && has_inline_sky {
            participants = participants.union(&PassOwners::system(SKY_SYSTEM));
        }
        if let Some(contrib) = contrib {
            participants = participants.union(contrib);
        }
        if participants.is_empty() {
            PassOwners::system(RENDERER_SYSTEM)
        } else {
            participants
        }
    }
}

/// The systems of each pass a timing batch reserves, resolved from the pass's key and the scene
/// being recorded. The compiled graph holds none of this. Each key resolves once for a scene, so
/// a static scene reserves its slots without allocating.
#[derive(Debug, Default)]
pub(crate) struct TimedOwners {
    contribution: ContributionOwners,
    scene: ScenePassContext,
    /// Resolved passes in ascending key order.
    resolved: Vec<(crate::pass_key::PassKey, PassOwners)>,
    unknown: PassOwners,
}

impl TimedOwners {
    pub(super) fn resolve<'a>(&'a mut self, source: Attribution<'a>) -> &'a PassOwners {
        match source {
            Attribution::Recorded(owners) => owners,
            Attribution::Declared(key) => self.of(key),
        }
    }

    /// Take the scene whose passes are reserved next, dropping another scene's owners.
    pub(crate) fn time_scene(
        &mut self,
        contribution: &ContributionOwners,
        scene: ScenePassContext,
    ) {
        if self.scene != scene || !self.contribution.same_storage(contribution) {
            self.contribution = contribution.clone();
            self.scene = scene;
            self.resolved.clear();
        }
    }

    /// The systems that record the pass declared with `key`; unknown for a pass without one.
    pub(crate) fn of(&mut self, key: Option<crate::pass_key::PassKey>) -> &PassOwners {
        let Some(key) = key else {
            return &self.unknown;
        };
        let index = match self.resolved.binary_search_by_key(&key, |entry| entry.0) {
            Ok(index) => index,
            Err(index) => {
                let owners = self.contribution.resolve(key, &key.owners(), self.scene);
                self.resolved.insert(index, (key, owners));
                index
            }
        };
        &self.resolved[index].1
    }
}

impl ContributionOwnersInner {
    /// The owners of a contributed pass by its key, or `None` for a key the renderer owns.
    fn contributed(&self, key: crate::pass_key::PassKey) -> Option<PassOwners> {
        use crate::pass_key::PassKey;
        let indexed = |owners: &[PassOwners], index: u32| {
            usize::try_from(index)
                .ok()
                .and_then(|index| owners.get(index))
                .cloned()
                .unwrap_or_default()
        };
        match key {
            PassKey::ContributionUpload => Some(self.upload.clone().unwrap_or_default()),
            PassKey::ContributionCompute => Some(self.compute.clone().unwrap_or_default()),
            PassKey::Effect(index) => Some(indexed(&self.effects, index)),
            PassKey::AfterOpaque(index) => Some(indexed(&self.after_opaque, index)),
            _ => None,
        }
    }
}
