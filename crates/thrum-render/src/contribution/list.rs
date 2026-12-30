//! One flat, ordered table of replaceable features. Each published slot has its own view lifetime.

use std::sync::Arc;

use crate::error::frame::FrameError;
use crate::features::{
    capabilities::{FeatureCapabilities, FeatureSlot, LampShadow, ShadowCapability, ViewSupport},
    effect::{
        after_opaque::AfterOpaqueImages,
        declaration::{EffectGraph, SunPathResources, ViewVolumeResources},
        draw::EffectDrawTarget,
    },
    entry::{self, FeatureCameras as _, FeatureDraw as _, FeatureEntry},
    frame::{ContributionFrame, ContributionPasses, SceneDrawStage, SpriteContributionSurface},
    observation::{ForwardIdentityDemand, ForwardIdentityGrant, ForwardObservationRefusal},
    rays::RayInstances,
    shadow::{SecondaryShadowCascade, bounds::ShadowBounds, changes::CasterChanges},
    surface::{Rebuild, SceneSurface},
    view_state::{FeatureView, RenderFeature},
    views::{SecondaryViewFrame, SecondaryViewSlot},
};
use crate::resources::quality::{QualityError, QualityInvalidation, QualityKnob};

mod place;
pub use place::FeaturePlace;

impl FeaturePlace {
    /// Retain the last accepted post if the role is wrong or the member is a
    /// table. Use [`Self::try_put`] when a caller needs to report the refusal.
    pub fn put(&self, member: Option<Box<dyn FeatureEntry>>) {
        drop(self.try_put(member));
    }

    /// Queue a single matching feature, or clear this place.
    ///
    /// # Errors
    /// Rejects a different role or a nested table before changing the pending post.
    pub fn try_put(&self, member: Option<Box<dyn FeatureEntry>>) -> Result<(), FrameError> {
        if let Some(entry) = &member {
            if (entry.as_ref() as &dyn std::any::Any).is::<FeatureTable>() {
                return Err(FrameError::InvalidState(
                    "a place can hold only an individual feature",
                ));
            }
            if entry.declared().slot != self.slot() {
                return Err(FrameError::InvalidState(
                    "posted feature does not match the reserved slot",
                ));
            }
        }
        self.post(member);
        Ok(())
    }
}

/// Contributions in game-selected order. Empty lists add no graph passes.
#[derive(Default)]
pub struct FeatureTable {
    entries: Vec<Box<dyn FeatureEntry>>,
    slots: Vec<Slot>,
    pass_counts: Vec<usize>,
    tick_counts: Vec<usize>,
    after_counts: Vec<usize>,
    staged: Option<Vec<bool>>,
    refused: std::cell::Cell<Option<&'static str>>,
}

// A camera retains a reference to the installation it belongs to. Even a new
// table with the same roles in the same order cannot claim an older history.
struct Slot {
    role: FeatureSlot,
    installation: Arc<()>,
    place: Option<FeaturePlace>,
}

impl FeatureTable {
    /// Construct an ordered attachment. Each member keeps its own GPU state.
    pub fn new(entries: Vec<Box<dyn FeatureEntry>>) -> Self {
        let mut table = Self::default();
        for entry in entries {
            table.push(entry);
        }
        table
    }

    /// Add a place whose member the host changes while the scene runs, after the members there are.
    /// It starts with what has been put there, or empty.
    pub fn push_place(&mut self, place: FeaturePlace) {
        let first = place.take().unwrap_or_else(|| Box::new(place::Vacant));
        let slot = place.slot();
        self.install(slot, first, Some(place));
    }

    /// Add a member after the others.
    pub fn push(&mut self, mut member: Box<dyn FeatureEntry>) {
        if let Some(table) = (member.as_mut() as &mut dyn std::any::Any).downcast_mut::<Self>() {
            // Composing two scene kits never wraps one forwarding table in another.
            for (entry, slot) in table.entries.drain(..).zip(table.slots.drain(..)) {
                self.install(slot.role, entry, slot.place);
            }
        } else {
            self.install(member.declared().slot, member, None);
        }
    }

    /// The stable world position of a named role, even while it is vacant.
    #[must_use]
    pub fn position(&self, slot: FeatureSlot) -> Option<usize> {
        if slot == FeatureSlot::Additional {
            return None;
        }
        self.slots.iter().position(|item| item.role == slot)
    }

    fn install(
        &mut self,
        role: FeatureSlot,
        member: Box<dyn FeatureEntry>,
        place: Option<FeaturePlace>,
    ) {
        let slot = Slot {
            role,
            installation: Arc::new(()),
            place,
        };
        self.staged = None;
        if let Some(index) = self.position(role) {
            self.entries[index] = member;
            self.slots[index] = slot;
        } else {
            self.entries.push(member);
            self.slots.push(slot);
        }
    }

    fn rebuild_members(
        &mut self,
        surface: &SceneSurface<'_>,
        rebuild: Rebuild,
    ) -> Result<(), FrameError> {
        let identity_supported = self.supports_forward_identity();
        let mut first = 0;
        let staged = self.staged.take().filter(|_| rebuild == Rebuild::InPlace);
        let mut index = 0;
        self.rebuild_entries(|entry| {
            let changed = staged.as_ref().is_none_or(|members| members[index]);
            index += 1;
            if !changed {
                return Ok(());
            }
            let end = first + entry.secondary_view_slots().len();
            let mut member = surface.clone();
            if !entry.secondary_views_enabled() {
                member.secondary_surfaces.clear();
            }
            if !identity_supported {
                member.forward_identity = None;
            }
            member.secondary_views =
                surface
                    .secondary_views
                    .get(first..end)
                    .ok_or(FrameError::InvalidState(
                        "secondary view declaration changed during rebuild",
                    ))?;
            if rebuild == Rebuild::Attachment {
                entry.rebuild_for_attachment(&member)?;
            } else {
                entry.rebuild(&member)?;
            }
            first = end;
            Ok(())
        })
    }

    pub(crate) fn rebuild_entries(
        &mut self,
        mut rebuild: impl FnMut(&mut dyn FeatureEntry) -> Result<(), FrameError>,
    ) -> Result<(), FrameError> {
        self.pass_counts.clear();
        self.tick_counts.clear();
        self.after_counts.clear();
        for entry in &mut self.entries {
            if let Err(error) = rebuild(entry.as_mut()) {
                self.refused.set(Some(entry.name()));
                return Err(error);
            }
            let graph = entry.effect_graph();
            graph
                .validate()
                .map_err(FrameError::EffectGraph)
                .inspect_err(|_| self.refused.set(Some(entry.name())))?;
            self.pass_counts.push(graph.passes.len());
            self.tick_counts.push(graph.tick_passes.len());
            self.after_counts.push(graph.after_opaque.len());
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn validate_member(
        graph: &EffectGraph,
        targets: &std::collections::BTreeMap<usize, EffectDrawTarget>,
    ) -> Result<(), FrameError> {
        graph.validate().map_err(FrameError::EffectGraph)?;
        if targets.keys().any(|&index| index >= graph.passes.len()) {
            return Err(FrameError::InvalidState(
                "effect draw target lies outside its feature",
            ));
        }
        Ok(())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn resize_job(
        &self,
        extent: Option<[u32; 2]>,
        resize_secondary: bool,
    ) -> Result<Option<entry::ExtentResizeJob>, FrameError> {
        let mut first = 0;
        let mut members = Vec::with_capacity(self.entries.len());
        for entry in &self.entries {
            let end = first + entry.secondary_view_slots().len();
            let job = if let Some(extent) =
                extent.filter(|&extent| entry.needs_render_capacity(extent))
            {
                entry.extent_resize_job(extent, resize_secondary)?
            } else if resize_secondary {
                entry.secondary_resize_job()?.map(|job| {
                    let job: entry::ExtentResizeJob =
                        Box::new(move |slots| job(slots.expect("replacement secondary views")));
                    job
                })
            } else {
                None
            };
            let graph = entry.effect_graph();
            let targets: std::collections::BTreeMap<_, _> = (0..graph.passes.len())
                .filter_map(|index| {
                    entry
                        .effect_draw_target(index)
                        .map(|target| (index, target.clone()))
                })
                .collect();
            members.push((first..end, job, graph, targets));
            first = end;
        }
        let needs_job = match extent {
            None => first != 0,
            Some(_) => {
                (resize_secondary && first != 0)
                    || members.iter().any(|(_, job, _, _)| job.is_some())
            }
        };
        if !needs_job {
            return Ok(None);
        }
        Ok(Some(Box::new(move |slots| {
            let mut replacements = Vec::with_capacity(members.len());
            let mut graphs = Vec::with_capacity(members.len());
            let mut draw_targets = Vec::new();
            let mut first_pass = 0;
            for (range, job, graph, targets) in members {
                let member_slots = slots
                    .map(|views| {
                        views.get(range).ok_or(FrameError::InvalidState(
                            "secondary view declaration changed during preparation",
                        ))
                    })
                    .transpose()?;
                let replacement = job.map(|job| job(member_slots)).transpose()?;
                let (graph, targets) = replacement.as_ref().map_or((graph, targets), |next| {
                    (next.graph.clone(), next.draw_targets.clone())
                });
                Self::validate_member(&graph, &targets)?;
                draw_targets.extend(
                    targets
                        .into_iter()
                        .map(|(index, target)| (first_pass + index, target)),
                );
                first_pass += graph.passes.len();
                graphs.push(graph);
                replacements.push(replacement);
            }
            let combined = Self::combined_graph(graphs);
            combined.validate().map_err(FrameError::EffectGraph)?;
            Ok(
                entry::SecondaryResize::new(combined, move |owner: &mut Self| {
                    for (index, replacement) in replacements.into_iter().enumerate() {
                        if let Some(next) = replacement {
                            owner.pass_counts[index] = next.graph.passes.len();
                            owner.tick_counts[index] = next.graph.tick_passes.len();
                            owner.after_counts[index] = next.graph.after_opaque.len();
                            next.publish(owner.entries[index].as_mut());
                        }
                    }
                })
                .with_effect_draw_targets(draw_targets),
            )
        })))
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn prepare_members(
        &self,
        mut prepare: impl FnMut(&dyn FeatureEntry) -> Result<entry::ContributionCandidate, FrameError>,
    ) -> Result<entry::ContributionCandidate, FrameError> {
        let mut candidates = self
            .entries
            .iter()
            .map(|member| {
                prepare(member.as_ref())
                    .and_then(|candidate| {
                        Self::validate_member(&candidate.graph, &candidate.draw_targets)?;
                        Ok(candidate)
                    })
                    .inspect_err(|_| self.refused.set(Some(member.name())))
            })
            .collect::<Result<Vec<_>, _>>()?;
        let passes = candidates
            .iter()
            .fold(ContributionPasses::default(), |mut passes, member| {
                passes.upload |= member.passes.upload;
                passes.compute |= member.passes.compute;
                passes
            });
        let graph = Self::combined_graph(candidates.iter().map(|member| member.graph.clone()));
        graph.validate().map_err(FrameError::EffectGraph)?;
        let owners = crate::timing::ContributionOwners::of(self, &EffectGraph::default()).combined(
            self.entries
                .iter()
                .zip(&candidates)
                .map(|(entry, candidate)| {
                    (
                        candidate.passes.upload,
                        candidate.passes.compute,
                        candidate.owners(entry.as_ref()),
                    )
                }),
        );
        let initialization = candidates
            .iter_mut()
            .flat_map(|candidate| std::mem::take(&mut candidate.initialization))
            .collect();
        let mut first_pass = 0;
        let mut draw_targets = Vec::new();
        for candidate in &mut candidates {
            draw_targets.extend(
                std::mem::take(&mut candidate.draw_targets)
                    .into_iter()
                    .map(|(index, target)| (first_pass + index, target)),
            );
            first_pass += candidate.graph.passes.len();
        }
        Ok(
            entry::ContributionCandidate::new(passes, graph, move |owner: &mut Self| {
                owner.pass_counts.clear();
                owner.tick_counts.clear();
                owner.after_counts.clear();
                for (entry, candidate) in owner.entries.iter_mut().zip(candidates) {
                    owner.pass_counts.push(candidate.graph.passes.len());
                    owner.tick_counts.push(candidate.graph.tick_passes.len());
                    owner.after_counts.push(candidate.graph.after_opaque.len());
                    candidate.commit(entry.as_mut());
                }
            })
            .with_owners(Some(owners))
            .with_initialization(initialization)
            .with_effect_draw_targets(draw_targets),
        )
    }

    /// Whose after-opaque pass has this number, and which of its own it is.
    fn after_member(&self, mut index: usize) -> Option<(&dyn FeatureEntry, usize)> {
        for (entry, &count) in self.entries.iter().zip(&self.after_counts) {
            if index < count {
                return Some((entry.as_ref(), index));
            }
            index -= count;
        }
        None
    }

    fn tick_member(&self, mut index: usize) -> Option<(usize, usize)> {
        for (member, &count) in self.tick_counts.iter().enumerate() {
            if index < count {
                return Some((member, index));
            }
            index -= count;
        }
        None
    }

    fn combined_graph(declarations: impl IntoIterator<Item = EffectGraph>) -> EffectGraph {
        let mut graph = EffectGraph::default();
        for (member, mut declaration) in declarations.into_iter().enumerate() {
            let offset = graph.resources.len();
            // The public infallible declaration also runs before preparation.
            // Keep invalid local references invalid under every nesting depth.
            let local = declaration.resources.len();
            let relocate = |index: usize| {
                if index < local {
                    offset + index
                } else {
                    usize::MAX
                }
            };
            for pass in &mut declaration.passes {
                pass.name = format!("effect {member}: {}", pass.name);
            }
            for pass in &mut declaration.tick_passes {
                pass.name = format!("effect {member}: {}", pass.name);
            }
            let simulate = declaration
                .passes
                .iter_mut()
                .flat_map(|pass| &mut pass.accesses);
            let ticks = declaration
                .tick_passes
                .iter_mut()
                .flat_map(|pass| &mut pass.reads);
            let late = declaration
                .after_opaque
                .iter_mut()
                .flat_map(|pass| &mut pass.accesses);
            for access in simulate
                .chain(ticks)
                .chain(late)
                .chain(&mut declaration.opaque_reads)
            {
                access.resource = relocate(access.resource);
            }
            let mut owners = std::collections::BTreeMap::new();
            for (_, scope) in &mut declaration.resources {
                if let crate::graph::ResourceScope::Persistent { owner, .. }
                | crate::graph::ResourceScope::History { owner, .. } = scope
                {
                    let next = (offset + owners.len()) as u64;
                    *owner = *owners.entry(*owner).or_insert(next);
                }
            }
            graph.resources.extend(declaration.resources);
            graph.opaque_reads.extend(declaration.opaque_reads);
            graph.late_sun_visibility |= declaration.late_sun_visibility;
            graph
                .sun_paths
                .extend(
                    declaration
                        .sun_paths
                        .into_iter()
                        .map(|path| SunPathResources {
                            optical_depth: relocate(path.optical_depth),
                            mapping: relocate(path.mapping),
                        }),
                );
            graph
                .view_volume_media
                .extend(declaration.view_volume_media.into_iter().map(|input| {
                    ViewVolumeResources {
                        coefficients: relocate(input.coefficients),
                        ground_band: input.ground_band.map(relocate),
                    }
                }));
            graph
                .sky_overlays
                .extend(declaration.sky_overlays.into_iter().map(relocate));
            let first = graph.passes.len();
            graph
                .chained
                .extend(declaration.chained.into_iter().map(|index| {
                    if (1..declaration.passes.len()).contains(&index) {
                        first + index
                    } else {
                        usize::MAX
                    }
                }));
            graph.passes.extend(declaration.passes);
            graph.tick_passes.extend(declaration.tick_passes);
            let after_count = declaration.after_opaque.len();
            for pass in &mut declaration.after_opaque {
                pass.name = format!("effect {member}: {}", pass.name);
                if let AfterOpaqueImages::Sample { producer, .. } = &mut pass.images {
                    *producer = if *producer < after_count {
                        graph.after_opaque.len() + *producer
                    } else {
                        usize::MAX
                    };
                }
            }
            graph.after_opaque.extend(declaration.after_opaque);
        }
        graph
    }
}

/// Retained state for one camera. A replaced slot cannot reuse the previous
/// feature's history even when both features have the same Rust type.
#[derive(Default)]
pub struct TableViews(Vec<(Option<Arc<()>>, FeatureView)>);

impl RenderFeature for FeatureTable {
    type ViewState = TableViews;
    fn settled(&self, still_frames: u32) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.view_settled(still_frames))
    }
    fn capabilities(&self) -> FeatureCapabilities {
        let mut sun = false;
        let mut lamp = false;
        let mut draws = false;
        let mut requests = false;
        let mut rays = false;
        for entry in &self.entries {
            let FeatureCapabilities {
                slot: _,
                shadows,
                views,
                ray_instances,
            } = entry.declared();
            sun |= shadows.sun();
            lamp |= shadows.lamp();
            draws |= matches!(views, ViewSupport::Secondary | ViewSupport::Both);
            requests |= matches!(views, ViewSupport::Producer | ViewSupport::Both);
            rays |= ray_instances;
        }
        let shadows = if sun || lamp {
            ShadowCapability::Cast {
                sun,
                lamp: if lamp {
                    LampShadow::Draw
                } else {
                    LampShadow::Exempt("no member casts into lamp faces")
                },
            }
        } else {
            ShadowCapability::None
        };
        FeatureCapabilities {
            slot: FeatureSlot::Additional,
            shadows,
            views: match (draws, requests) {
                (true, true) => ViewSupport::Both,
                (true, false) => ViewSupport::Secondary,
                (false, true) => ViewSupport::Producer,
                (false, false) => ViewSupport::Primary,
            },
            ray_instances: rays,
        }
    }
    fn create_view(&self, surface: &SceneSurface<'_>) -> Result<TableViews, FrameError> {
        let mut views = Vec::with_capacity(self.entries.len());
        for (entry, slot) in self.entries.iter().zip(&self.slots) {
            views.push((
                Some(Arc::clone(&slot.installation)),
                entry.camera_storage(surface)?,
            ));
        }
        Ok(TableViews(views))
    }
    fn exchange_view(&mut self, state: &mut TableViews) {
        state.0.resize_with(self.entries.len(), Default::default);
        for ((entry, slot), (saved, view)) in
            self.entries.iter_mut().zip(&self.slots).zip(&mut state.0)
        {
            if saved
                .as_ref()
                .is_none_or(|id| !Arc::ptr_eq(id, &slot.installation))
            {
                *view = FeatureView::default();
                *saved = Some(Arc::clone(&slot.installation));
            }
            entry.swap_view(view);
        }
    }
}

impl entry::FeatureDraw for FeatureTable {
    /// The member that refused its last preparation, once one has.
    fn name(&self) -> &'static str {
        self.refused.get().unwrap_or(std::any::type_name::<Self>())
    }
    fn draw_stages(&self) -> Vec<SceneDrawStage> {
        self.entries
            .iter()
            .flat_map(|entry| entry.draw_stages())
            .collect()
    }
    fn draw(&self, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            entry.draw(pass);
        }
    }
    fn supports_forward_identity(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.supports_forward_identity())
    }
    fn collect_forward_identity_demands(
        &self,
        frame: &ContributionFrame,
        demands: &mut Vec<ForwardIdentityDemand>,
    ) {
        for entry in &self.entries {
            entry.collect_forward_identity_demands(frame, demands);
        }
    }
    fn apply_forward_identity_grants(
        &mut self,
        grants: &mut &[ForwardIdentityGrant],
    ) -> Result<(), ForwardObservationRefusal> {
        for entry in &mut self.entries {
            entry.apply_forward_identity_grants(grants)?;
        }
        Ok(())
    }
    fn clear_forward_identity_grants(&mut self) {
        for entry in &mut self.entries {
            entry.clear_forward_identity_grants();
        }
    }
    fn draw_with_identity(&self, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            entry.draw_with_identity(pass);
        }
    }
    fn place_shaded(&mut self, rows: &[crate::synthetic::surfaces::ShadedRow]) {
        for entry in &mut self.entries {
            entry.place_shaded(rows);
        }
    }

    fn shades(&self) -> bool {
        self.entries.iter().any(|entry| entry.shades())
    }

    fn draw_shaded(&self, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            entry.draw_shaded(pass);
        }
    }
    fn pass_owners(&self, pass: crate::timing::ContributedPass) -> crate::timing::PassOwners {
        use crate::timing::{ContributedPass, PassOwners};
        let union_of = |iter: Box<dyn Iterator<Item = PassOwners> + '_>| {
            iter.fold(PassOwners::none(), |acc, next| acc.union(&next))
        };
        match pass {
            ContributedPass::Opaque | ContributedPass::AmbientReceiver => union_of(Box::new(
                self.entries.iter().map(|entry| entry.pass_owners(pass)),
            )),
            ContributedPass::Shadow => {
                let any_bounds = self
                    .entries
                    .iter()
                    .any(|entry| entry.shadow_bounds().is_some());
                union_of(Box::new(
                    self.entries
                        .iter()
                        .filter(move |entry| !any_bounds || entry.shadow_bounds().is_some())
                        .map(|entry| entry.pass_owners(ContributedPass::Shadow)),
                ))
            }
            ContributedPass::SecondaryOpaque => union_of(Box::new(
                self.entries
                    .iter()
                    .filter(|entry| entry.secondary_views_enabled())
                    .map(|entry| entry.pass_owners(ContributedPass::SecondaryOpaque)),
            )),
            ContributedPass::SecondaryShadow => {
                let any_bounds = self
                    .entries
                    .iter()
                    .filter(|entry| entry.secondary_views_enabled())
                    .any(|entry| entry.shadow_bounds().is_some());
                union_of(Box::new(
                    self.entries
                        .iter()
                        .filter(move |entry| {
                            entry.secondary_views_enabled()
                                && (!any_bounds || entry.shadow_bounds().is_some())
                        })
                        .map(|entry| entry.pass_owners(ContributedPass::SecondaryShadow)),
                ))
            }
            ContributedPass::Upload => union_of(Box::new(
                self.entries
                    .iter()
                    .filter(|entry| entry.passes().upload)
                    .map(|entry| entry.pass_owners(ContributedPass::Upload)),
            )),
            ContributedPass::Compute => union_of(Box::new(
                self.entries
                    .iter()
                    .filter(|entry| entry.passes().compute)
                    .map(|entry| entry.pass_owners(ContributedPass::Compute)),
            )),
            ContributedPass::Effect(mut index) => {
                for (slot, entry) in self.entries.iter().enumerate() {
                    let count = self
                        .pass_counts
                        .get(slot)
                        .copied()
                        .unwrap_or_else(|| entry.effect_graph().passes.len());
                    if index < count {
                        return entry.pass_owners(ContributedPass::Effect(index));
                    }
                    index -= count;
                }
                PassOwners::unknown()
            }
            ContributedPass::AfterOpaque(mut index) => {
                for (slot, entry) in self.entries.iter().enumerate() {
                    let count = self
                        .after_counts
                        .get(slot)
                        .copied()
                        .unwrap_or_else(|| entry.effect_graph().after_opaque.len());
                    if index < count {
                        return entry.pass_owners(ContributedPass::AfterOpaque(index));
                    }
                    index -= count;
                }
                PassOwners::unknown()
            }
        }
    }
}
impl entry::FeatureLate for FeatureTable {
    fn draw_after_opaque(
        &self,
        mut index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        for (entry, count) in self.entries.iter().zip(self.after_counts.iter().copied()) {
            if index < count {
                entry.draw_after_opaque(index, pass, frame);
                return;
            }
            index -= count;
        }
    }
    fn after_opaque_runs(&self, mut index: usize, frame: &ContributionFrame) -> bool {
        for (entry, count) in self.entries.iter().zip(self.after_counts.iter().copied()) {
            if index < count {
                return entry.after_opaque_runs(index, frame);
            }
            index -= count;
        }
        false
    }
    fn encode_after_opaque(
        &mut self,
        mut index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        for (entry, count) in self
            .entries
            .iter_mut()
            .zip(self.after_counts.iter().copied())
        {
            if index < count {
                entry.encode_after_opaque(index, pass, frame);
                return;
            }
            index -= count;
        }
    }
    fn encode_after_opaque_readback(
        &mut self,
        mut index: usize,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        for (entry, count) in self
            .entries
            .iter_mut()
            .zip(self.after_counts.iter().copied())
        {
            if index < count {
                entry.encode_after_opaque_readback(index, encoder);
                return;
            }
            index -= count;
        }
    }
}
impl entry::FeaturePicking for FeatureTable {
    fn draw_picked(&self, picked: &mut crate::pick::PickPass<'_, '_>) {
        for entry in &self.entries {
            entry.draw_picked(picked);
        }
    }

    fn late_things(
        &self,
        index: usize,
        view: &crate::pick::PickView,
        frame: &ContributionFrame,
    ) -> Vec<crate::pick::Thing> {
        self.after_member(index)
            .map_or_else(Vec::new, |(entry, index)| {
                entry.late_things(index, view, frame)
            })
    }

    fn draw_late_thing(
        &self,
        index: usize,
        thing: &crate::pick::Thing,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        if let Some((entry, index)) = self.after_member(index) {
            entry.draw_late_thing(index, thing, pass, frame);
        }
    }

    fn thing_bounds(&self, thing: &crate::pick::Thing) -> Option<ShadowBounds> {
        self.entries
            .iter()
            .find_map(|entry| entry.thing_bounds(thing))
    }
}
impl entry::FeatureShadows for FeatureTable {
    fn requests_ray_hit_radiance(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.requests_ray_hit_radiance())
    }

    fn ray_instances(&self, instances: &mut RayInstances<'_>) {
        for entry in &self.entries {
            if entry.declared().ray_instances {
                entry.ray_instances(instances);
            }
        }
    }

    fn draw_ambient_receivers(&self, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            entry.draw_ambient_receivers(pass);
        }
    }
    fn shadow_bounds(&self) -> Option<ShadowBounds> {
        self.entries
            .iter()
            .filter_map(|entry| entry.shadow_bounds())
            .reduce(ShadowBounds::union)
    }
    fn caster_changes(&self, changes: &mut CasterChanges) {
        for entry in &self.entries {
            entry.caster_changes(changes);
        }
    }
    fn draw_shadow(&self, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            if entry.declared().shadows.sun() {
                entry.draw_shadow(pass);
            }
        }
    }

    fn draw_main_shadow(&self, cascade: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            if entry.declared().shadows.sun() {
                entry.draw_main_shadow(cascade, pass);
            }
        }
    }
    fn casters_beyond_rays(&self, boxes: &mut Vec<ShadowBounds>) {
        for entry in &self.entries {
            entry.casters_beyond_rays(boxes);
        }
    }
    fn draw_lamp_shadow(&self, face: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            if entry.declared().shadows.lamp() {
                entry.draw_lamp_shadow(face, pass);
            }
        }
    }
    fn main_shadow_drew(&self) -> bool {
        self.entries.iter().any(|entry| entry.main_shadow_drew())
    }
}
impl entry::FeatureCameras for FeatureTable {
    fn needs_render_capacity(&self, extent: [u32; 2]) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.needs_render_capacity(extent))
    }

    fn secondary_views_enabled(&self) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.secondary_views_enabled())
    }
    fn encode_secondary_upload(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        frame: &ContributionFrame,
        views: &[SecondaryViewFrame],
    ) {
        for entry in &mut self.entries {
            if entry.secondary_views_enabled() {
                entry.encode_secondary_upload(encoder, frame, views);
            }
        }
    }
    fn shades_secondary(&self, index: usize) -> bool {
        self.entries
            .iter()
            .any(|entry| entry.secondary_views_enabled() && entry.shades_secondary(index))
    }

    fn draw_secondary_shaded(&self, index: usize, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            if entry.secondary_views_enabled() && entry.shades_secondary(index) {
                entry.draw_secondary_shaded(index, pass);
            }
        }
    }

    fn draw_secondary(&self, index: usize, pass: &mut wgpu::RenderPass<'_>) {
        for entry in &self.entries {
            if entry.secondary_views_enabled() {
                entry.draw_secondary(index, pass);
            }
        }
    }
    fn draw_secondary_shadow(
        &self,
        index: usize,
        cascade: &SecondaryShadowCascade,
        pass: &mut wgpu::RenderPass<'_>,
    ) {
        for entry in &self.entries {
            if entry.secondary_views_enabled() {
                entry.draw_secondary_shadow(index, cascade, pass);
            }
        }
    }
    fn secondary_view_slots(&self) -> Vec<SecondaryViewSlot> {
        self.entries
            .iter()
            .flat_map(|entry| entry.secondary_view_slots())
            .collect()
    }
    #[cfg(not(target_arch = "wasm32"))]
    fn secondary_resize_job(&self) -> Result<Option<entry::SecondaryResizeJob>, FrameError> {
        Ok(self.resize_job(None, true)?.map(|job| {
            let job: entry::SecondaryResizeJob = Box::new(move |slots| job(Some(slots)));
            job
        }))
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn extent_resize_job(
        &self,
        extent: [u32; 2],
        resize_secondary: bool,
    ) -> Result<Option<entry::ExtentResizeJob>, FrameError> {
        self.resize_job(Some(extent), resize_secondary)
    }
}
impl entry::FeatureEffects for FeatureTable {
    fn effect_graph(&self) -> EffectGraph {
        Self::combined_graph(self.entries.iter().map(|entry| entry.effect_graph()))
    }
    fn tick_has_work(&self, index: usize) -> bool {
        self.tick_member(index)
            .is_some_and(|(member, local)| self.entries[member].tick_has_work(local))
    }

    fn encode_tick_upload(
        &mut self,
        index: usize,
        encoder: &mut wgpu::CommandEncoder,
        tick_duration: std::time::Duration,
    ) {
        if let Some((member, local)) = self.tick_member(index) {
            self.entries[member].encode_tick_upload(local, encoder, tick_duration);
        }
    }

    fn encode_tick(&mut self, index: usize, pass: &mut wgpu::ComputePass<'_>) {
        if let Some((member, local)) = self.tick_member(index) {
            self.entries[member].encode_tick(local, pass);
        }
    }

    fn encode_tick_readback(&mut self, index: usize, encoder: &mut wgpu::CommandEncoder) {
        if let Some((member, local)) = self.tick_member(index) {
            self.entries[member].encode_tick_readback(local, encoder);
        }
    }

    fn tick_submitted(&mut self, mut passes: &[usize]) {
        let mut first = 0;
        let mut local = Vec::new();
        for (entry, count) in self.entries.iter_mut().zip(&self.tick_counts) {
            let end = first + count;
            let split = passes.partition_point(|&index| index < end);
            if split != 0 {
                local.extend(passes[..split].iter().map(|index| index - first));
                entry.tick_submitted(&local);
                local.clear();
                passes = &passes[split..];
            }
            first = end;
        }
    }

    fn effect_runs(&self, mut index: usize, frame: &ContributionFrame) -> bool {
        for (entry, count) in self.entries.iter().zip(self.pass_counts.iter().copied()) {
            if index < count {
                return entry.effect_runs(index, frame);
            }
            index -= count;
        }
        false
    }
    fn encode_effect(
        &mut self,
        mut index: usize,
        pass: &mut wgpu::ComputePass<'_>,
        frame: &ContributionFrame,
    ) {
        for (entry, count) in self
            .entries
            .iter_mut()
            .zip(self.pass_counts.iter().copied())
        {
            if index < count {
                entry.encode_effect(index, pass, frame);
                return;
            }
            index -= count;
        }
    }

    fn effect_draw_target(&self, mut index: usize) -> Option<&EffectDrawTarget> {
        for (entry, &count) in self.entries.iter().zip(&self.pass_counts) {
            if index < count {
                return entry.effect_draw_target(index);
            }
            index -= count;
        }
        None
    }

    fn draw_effect(
        &mut self,
        mut index: usize,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        for (entry, &count) in self.entries.iter_mut().zip(&self.pass_counts) {
            if index < count {
                entry.draw_effect(index, pass, frame);
                return;
            }
            index -= count;
        }
    }

    fn encode_effect_readback(&mut self, mut index: usize, encoder: &mut wgpu::CommandEncoder) {
        for (entry, count) in self
            .entries
            .iter_mut()
            .zip(self.pass_counts.iter().copied())
        {
            if index < count {
                entry.encode_effect_readback(index, encoder);
                return;
            }
            index -= count;
        }
    }
}
impl entry::FeatureQuality for FeatureTable {
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        self.entries
            .iter()
            .enumerate()
            .flat_map(|(member, entry)| {
                entry.quality_knobs().into_iter().map(move |mut knob| {
                    knob.name = format!("{member}/{}", knob.name);
                    knob
                })
            })
            .collect()
    }
    fn set_quality_knob(&mut self, name: &str, value: u32) -> Result<(), QualityError> {
        let unknown = || QualityError::UnknownKnob { name: name.into() };
        let (member, local) = name.split_once('/').ok_or_else(unknown)?;
        let member: usize = member.parse().map_err(|_| unknown())?;
        self.entries
            .get_mut(member)
            .ok_or_else(unknown)?
            .set_quality_knob(local, value)
    }
    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        self.entries
            .iter_mut()
            .map(|entry| entry.commit_quality_knobs())
            .max()
            .unwrap_or_default()
    }
    fn owns_sun_path(&self) -> bool {
        self.entries.iter().any(|feature| feature.owns_sun_path())
    }

    fn stage_reprepare(&mut self, mut sun_path: Option<&mut crate::sun_path::SunPathProvider>) {
        // With identical primary bindings and no secondary views, siblings can
        // keep their validated materials. Recount all graph offsets either way.
        let before = sun_path.as_deref().copied();
        let primary_only = self.secondary_view_slots().is_empty();
        let mut changed = Vec::with_capacity(self.entries.len());
        let mut posted = vec![false; self.entries.len()];
        for ((entry, slot), changed) in self
            .entries
            .iter_mut()
            .zip(&mut self.slots)
            .zip(&mut posted)
        {
            if let Some(member) = slot.place.as_ref().and_then(FeaturePlace::take) {
                if entry.owns_sun_path()
                    && !member.owns_sun_path()
                    && let Some(provider) = sun_path.as_deref_mut()
                {
                    *provider = provider.disabled();
                }
                *entry = member;
                slot.installation = Arc::new(());
                *changed = true;
            }
        }
        for (entry, posted) in self.entries.iter_mut().zip(posted) {
            let pending = posted || entry.wants_reprepare();
            changed.push(pending);
            if pending {
                let provider = if entry.owns_sun_path() {
                    sun_path.as_deref_mut()
                } else {
                    None
                };
                entry.stage_reprepare(provider);
            }
        }
        self.staged = (primary_only
            && self.secondary_view_slots().is_empty()
            && before == sun_path.as_deref().copied()
            && changed.contains(&true))
        .then_some(changed);
    }
    fn reprepare_ready(&mut self) -> bool {
        self.entries.iter_mut().all(|entry| entry.reprepare_ready())
    }
    fn wants_reprepare(&self) -> bool {
        self.slots
            .iter()
            .any(|slot| slot.place.as_ref().is_some_and(FeaturePlace::waits))
            || self.entries.iter().any(|entry| entry.wants_reprepare())
    }
}
impl FeatureEntry for FeatureTable {
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        self.entries
            .iter()
            .all(|entry| entry.supports_candidate_preparation())
    }

    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        surface: &SceneSurface<'_>,
    ) -> Result<entry::ContributionCandidate, FrameError> {
        let identity_supported = self.supports_forward_identity();
        let mut first = 0;
        self.prepare_members(|entry| {
            let end = first + entry.secondary_view_slots().len();
            let mut member = surface.clone();
            if !entry.secondary_views_enabled() {
                member.secondary_surfaces.clear();
            }
            if !identity_supported {
                member.forward_identity = None;
            }
            member.secondary_views =
                surface
                    .secondary_views
                    .get(first..end)
                    .ok_or(FrameError::InvalidState(
                        "secondary view declaration changed during preparation",
                    ))?;
            first = end;
            entry.prepare_candidate(&member)
        })
    }

    fn passes(&self) -> ContributionPasses {
        self.entries
            .iter()
            .fold(ContributionPasses::default(), |mut passes, entry| {
                let member = entry.passes();
                passes.upload |= member.upload;
                passes.compute |= member.compute;
                passes
            })
    }

    fn sprite_stage_refusal(&self) -> Option<String> {
        self.entries
            .iter()
            .find_map(|entry| entry.sprite_stage_refusal())
    }

    fn rebuild_2d(&mut self, surface: &SpriteContributionSurface<'_>) -> Result<(), FrameError> {
        self.pass_counts.clear();
        self.tick_counts.clear();
        self.after_counts.clear();
        for entry in &mut self.entries {
            entry.rebuild_2d(surface)?;
            let graph = entry.effect_graph();
            graph.validate().map_err(FrameError::EffectGraph)?;
            graph
                .validate_2d_stages()
                .map_err(FrameError::EffectGraph)?;
            self.pass_counts.push(graph.passes.len());
            self.after_counts.push(0);
        }
        Ok(())
    }
    fn rebuild(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.rebuild_members(surface, surface.rebuild)
    }
    fn rebuild_for_attachment(&mut self, surface: &SceneSurface<'_>) -> Result<(), FrameError> {
        self.rebuild_members(surface, Rebuild::Attachment)
    }
    fn encode_upload(&mut self, encoder: &mut wgpu::CommandEncoder, frame: &ContributionFrame) {
        for entry in &mut self.entries {
            entry.encode_upload(encoder, frame);
        }
    }
    fn computes(&self, frame: &ContributionFrame) -> bool {
        self.entries.iter().any(|entry| entry.computes(frame))
    }
    fn encode_compute(&mut self, pass: &mut wgpu::ComputePass<'_>, frame: &ContributionFrame) {
        for entry in &mut self.entries {
            if entry.computes(frame) {
                entry.encode_compute(pass, frame);
            }
        }
    }
    fn encode_after_compute(&mut self, encoder: &mut wgpu::CommandEncoder) {
        for entry in &mut self.entries {
            entry.encode_after_compute(encoder);
        }
    }

    fn memory(&self) -> Vec<crate::memory::MemoryHeld> {
        crate::memory::join(self.entries.iter().flat_map(|entry| entry.memory()))
    }

    fn submitted(&mut self, history_advanced: bool) {
        let _ = self.submit_products(history_advanced);
    }

    fn submit_products(&mut self, history_advanced: bool) -> Option<crate::device::ProductSerial> {
        // Serials are ordered within the table's device generation. Commit
        // every member, including those after the first publication.
        self.entries
            .iter_mut()
            .filter_map(|entry| entry.submit_products(history_advanced))
            .max()
    }
}

#[cfg(test)]
mod tests {
    //! The list stands in front of its members, so a hook it leaves to the trait's default
    //! never reaches them. A probe behind it records the hooks that arrive.
    use super::*;
    use crate::contribution::{FeatureEffects as _, FeatureQuality as _};
    use std::sync::{Arc, Mutex};

    type Seen = Arc<Mutex<Vec<&'static str>>>;

    fn member_graph() -> EffectGraph {
        use super::super::{EffectCadence, EffectPass};
        use crate::graph::{ResourceDescriptor, ResourceScope};
        EffectGraph {
            resources: vec![(
                ResourceDescriptor::Buffer {
                    bytes: 4,
                    usage: wgpu::BufferUsages::STORAGE,
                },
                ResourceScope::Persistent {
                    owner: 0,
                    epoch: 0,
                    initialized: true,
                },
            )],
            passes: vec![EffectPass {
                name: "compute".to_owned(),
                cadence: EffectCadence::EveryFrame,
                async_eligible: false,
                accesses: Vec::new(),
            }],
            ..EffectGraph::default()
        }
    }

    #[test]
    fn member_opaque_and_late_reads_never_alias_a_sibling() {
        use super::super::{
            AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass, EffectAccess, EffectCadence,
        };
        for late in [false, true] {
            for id in [0, 1, usize::MAX] {
                let read = EffectAccess {
                    resource: id,
                    range: 0..4,
                    kind: crate::graph::AccessKind::StorageRead,
                    view: None,
                    history: None,
                };
                let mut member = member_graph();
                if late {
                    member.after_opaque.push(AfterOpaquePass {
                        name: "late".to_owned(),
                        kind: AfterOpaqueKind::Render,
                        cadence: EffectCadence::EveryFrame,
                        accesses: vec![read],
                        depth: false,
                        write_depth: false,
                        refraction: false,
                        images: AfterOpaqueImages::None,
                    });
                } else {
                    member.opaque_reads.push(read);
                }
                let combined =
                    FeatureTable::combined_graph([member_graph(), member, member_graph()]);
                assert_eq!(
                    combined.validate().is_ok(),
                    id == 0,
                    "late={late} resource={id}"
                );
            }
        }
    }
    #[test]
    fn member_compute_chains_need_a_predecessor_in_the_same_member() {
        for index in [0, 1, usize::MAX] {
            let mut member = member_graph();
            member.chained.push(index);
            let graph = FeatureTable::combined_graph([member_graph(), member, member_graph()]);
            assert!(
                graph.validate().is_err(),
                "index {index} crossed a member boundary"
            );
        }
    }
    #[test]
    fn member_provider_handles_never_escape_their_own_table() {
        use super::super::{SunPathResources, ViewVolumeResources};
        for index in [1, usize::MAX] {
            let mut member = member_graph();
            member.sky_overlays.push(index);
            member.sun_paths.push(SunPathResources {
                optical_depth: index,
                mapping: index,
            });
            member.view_volume_media.push(ViewVolumeResources {
                coefficients: index,
                ground_band: Some(index),
            });
            let graph = FeatureTable::combined_graph([member_graph(), member, member_graph()]);
            for id in [
                graph.sky_overlays[0],
                graph.sun_paths[0].optical_depth,
                graph.sun_paths[0].mapping,
                graph.view_volume_media[0].coefficients,
                graph.view_volume_media[0].ground_band.unwrap(),
            ] {
                assert!(
                    id >= graph.resources.len(),
                    "provider bound to sibling resource {id}"
                );
            }
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn member_timing_uses_the_graph_that_is_about_to_be_published() -> Result<(), FrameError> {
        use crate::contribution::{ContributionCandidate, EffectGraph};
        use crate::timing::{ContributedPass, ContributionOwners, PassOwners, ScenePassContext};
        struct Layer(&'static str, EffectGraph);
        impl RenderFeature for Layer {
            type ViewState = ();
            fn capabilities(&self) -> FeatureCapabilities {
                use crate::contribution::{
                    FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
                };
                FeatureCapabilities {
                    slot: FeatureSlot::Additional,
                    shadows: ShadowCapability::None,
                    views: ViewSupport::Primary,
                    ray_instances: false,
                }
            }
            fn exchange_view(&mut self, (): &mut Self::ViewState) {}
        }

        impl crate::contribution::FeatureDraw for Layer {
            fn pass_owners(&self, _: ContributedPass) -> PassOwners {
                PassOwners::system(self.0)
            }
        }
        impl crate::contribution::FeatureLate for Layer {}
        impl crate::contribution::FeaturePicking for Layer {}
        impl crate::contribution::FeatureShadows for Layer {}
        impl crate::contribution::FeatureCameras for Layer {}
        impl crate::contribution::FeatureEffects for Layer {
            fn effect_graph(&self) -> EffectGraph {
                self.1.clone()
            }
        }
        impl crate::contribution::FeatureQuality for Layer {}
        impl FeatureEntry for Layer {
            fn passes(&self) -> ContributionPasses {
                ContributionPasses::default()
            }
            fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
                Ok(())
            }
            fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
        }
        let mut group = FeatureTable::new(vec![
            Box::new(Layer("clouds", EffectGraph::default())),
            Box::new(Layer("lake", member_graph())),
        ]);
        let candidate = group.prepare_members(|_| {
            let graph = member_graph();
            Ok(ContributionCandidate::new(
                ContributionPasses::default(),
                graph.clone(),
                move |owner: &mut Layer| owner.1 = graph,
            ))
        })?;
        let read = |owners: &ContributionOwners, index| {
            owners.resolve(
                crate::pass_key::PassKey::Effect(
                    crate::pass_key::ContributionIndex::new(index).unwrap(),
                )
                .attribution(),
                ScenePassContext::default(),
            )
        };
        let staged = candidate.owners(&group);
        assert_eq!(read(&staged, 0), PassOwners::system("clouds"));
        assert_eq!(read(&staged, 1), PassOwners::system("lake"));
        candidate.commit(&mut group);
        let installed = ContributionOwners::of(&group, &group.effect_graph());
        for i in [0, 1] {
            assert_eq!(read(&staged, i), read(&installed, i));
        }
        Ok(())
    }

    #[test]
    fn simulate_draw_rules_reject_an_index_into_the_next_member() {
        use super::super::{EffectAccess, EffectCadence, EffectGraph, EffectPass};
        use crate::{
            error::EffectGraphError,
            graph::{AccessKind, ResourceDescriptor, ResourceScope, TextureKind},
        };

        let member = |resource| EffectGraph {
            resources: vec![(
                ResourceDescriptor::Texture {
                    dimension: TextureKind::D2,
                    width: 4,
                    height: 4,
                    layers: 1,
                    mips: 1,
                    samples: 1,
                    format: wgpu::TextureFormat::Rgba16Float,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                },
                ResourceScope::Persistent {
                    owner: 0,
                    epoch: 0,
                    initialized: false,
                },
            )],
            passes: vec![EffectPass {
                name: "local draw".into(),
                cadence: EffectCadence::EveryFrame,
                async_eligible: false,
                accesses: vec![EffectAccess {
                    resource,
                    range: 0..1,
                    kind: AccessKind::AttachmentClear,
                    view: None,
                    history: None,
                }],
            }],
            ..EffectGraph::default()
        };
        assert_eq!(
            FeatureTable::combined_graph([member(0), member(0)]).validate(),
            Ok(())
        );
        let invalid = FeatureTable::combined_graph([member(1), member(0)]);
        assert_eq!(invalid.resources.len(), 2);
        assert_eq!(
            invalid.validate(),
            Err(EffectGraphError::UnknownSimulateResource(
                "effect 0: local draw".into()
            ))
        );
    }

    #[test]
    fn a_tick_pass_can_only_reference_its_own_members_resources() {
        use super::super::{EffectAccess, EffectGraph, TickPass};
        use crate::graph::{AccessKind, ResourceDescriptor, ResourceScope};

        let resource = (
            ResourceDescriptor::Buffer {
                bytes: 4,
                usage: wgpu::BufferUsages::STORAGE,
            },
            ResourceScope::Persistent {
                owner: 0,
                epoch: 0,
                initialized: true,
            },
        );
        let member = |index| EffectGraph {
            resources: vec![resource.clone()],
            tick_passes: vec![TickPass {
                name: "local query".into(),
                reads: vec![EffectAccess {
                    resource: index,
                    range: 0..4,
                    kind: AccessKind::StorageRead,
                    view: None,
                    history: None,
                }],
            }],
            ..EffectGraph::default()
        };
        let nested = FeatureTable::combined_graph([member(0), member(0)]);
        let valid = FeatureTable::combined_graph([member(0), nested.clone()]);
        assert_eq!(valid.tick_passes[2].reads[0].resource, 2);
        assert_eq!(valid.validate(), Ok(()));
        let invalid = FeatureTable::combined_graph([member(1), nested]);
        assert_eq!(
            invalid.validate(),
            Err(crate::error::EffectGraphError::UnknownEffectResource)
        );
    }

    #[test]
    fn a_nested_list_offsets_passes_and_resources() {
        use crate::{
            contribution::{
                EffectAccess, EffectCadence, EffectGraph, EffectPass, SunPathResources,
            },
            graph::{AccessKind, ResourceDescriptor, ResourceScope, TextureKind},
        };
        let imported = ResourceScope::Imported { initialized: true };
        let buffer = |bytes| {
            (
                ResourceDescriptor::Buffer {
                    bytes,
                    usage: wgpu::BufferUsages::UNIFORM,
                },
                imported,
            )
        };
        let mapping_bytes = size_of::<crate::atmosphere::GpuSunMapping>() as u64;
        let read = |resource, kind, range| EffectAccess {
            resource,
            kind,
            range,
            view: None,
            history: None,
        };
        let pass = |name: &str| EffectPass {
            name: name.into(),
            cadence: EffectCadence::EveryFrame,
            async_eligible: false,
            accesses: Vec::new(),
        };
        let prefix = EffectGraph {
            resources: vec![buffer(4)],
            passes: vec![pass("prefix")],
            ..EffectGraph::default()
        };
        let provider = EffectGraph {
            resources: vec![
                (
                    ResourceDescriptor::Texture {
                        dimension: TextureKind::D2,
                        width: 2,
                        height: 2,
                        layers: 1,
                        mips: 1,
                        samples: 1,
                        format: wgpu::TextureFormat::Rgba16Float,
                        usage: wgpu::TextureUsages::TEXTURE_BINDING,
                    },
                    imported,
                ),
                buffer(mapping_bytes),
            ],
            opaque_reads: vec![
                read(0, AccessKind::SampledRead, 0..1),
                read(1, AccessKind::UniformRead, 0..mapping_bytes),
            ],
            passes: vec![pass("field"), pass("its mips")],
            chained: vec![1],
            sun_paths: vec![SunPathResources {
                optical_depth: 0,
                mapping: 1,
            }],
            ..EffectGraph::default()
        };
        let nested = FeatureTable::combined_graph([prefix.clone(), provider.clone()]);
        let graph = FeatureTable::combined_graph([prefix, nested]);
        assert_eq!(
            graph.sun_paths,
            [SunPathResources {
                optical_depth: 2,
                mapping: 3
            }]
        );
        assert_eq!(graph.chained, [3], "the provider's second pass");
        assert_eq!(graph.opaque_reads[0].resource, 2);
        assert_eq!(graph.opaque_reads[1].resource, 3);
        graph.validate().expect("combined Sun path");
        let duplicate = FeatureTable::combined_graph([provider, graph]);
        assert_eq!(
            duplicate.validate(),
            Err(crate::error::EffectGraphError::DuplicateSunPath)
        );
    }

    struct Probe(Seen, Option<crate::device::ProductSerial>);

    impl Probe {
        fn saw(&self, hook: &'static str) {
            self.0.lock().expect("probe record").push(hook);
        }
    }

    impl RenderFeature for Probe {
        type ViewState = ();
        fn capabilities(&self) -> FeatureCapabilities {
            use crate::contribution::{
                FeatureCapabilities, FeatureSlot, ShadowCapability, ViewSupport,
            };
            FeatureCapabilities {
                slot: FeatureSlot::Additional,
                shadows: ShadowCapability::None,
                views: ViewSupport::Primary,
                ray_instances: false,
            }
        }
        fn exchange_view(&mut self, (): &mut Self::ViewState) {}
    }

    impl crate::contribution::FeatureDraw for Probe {
        fn draw(&self, _: &mut wgpu::RenderPass<'_>) {
            self.saw("draw");
        }
    }
    impl crate::contribution::FeatureLate for Probe {}
    impl crate::contribution::FeaturePicking for Probe {}
    impl crate::contribution::FeatureShadows for Probe {}
    impl crate::contribution::FeatureCameras for Probe {}
    impl crate::contribution::FeatureEffects for Probe {}
    impl crate::contribution::FeatureQuality for Probe {}
    impl FeatureEntry for Probe {
        fn passes(&self) -> ContributionPasses {
            self.saw("passes");
            ContributionPasses {
                upload: true,
                compute: true,
            }
        }
        fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
            self.saw("rebuild");
            Ok(())
        }
        fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {
            self.saw("encode_upload");
        }
        fn computes(&self, _: &ContributionFrame) -> bool {
            self.saw("computes");
            true
        }
        fn encode_compute(&mut self, _: &mut wgpu::ComputePass<'_>, _: &ContributionFrame) {
            self.saw("encode_compute");
        }
        fn encode_after_compute(&mut self, _: &mut wgpu::CommandEncoder) {
            self.saw("encode_after_compute");
        }
        fn submitted(&mut self, history_advanced: bool) {
            self.saw(if history_advanced {
                "submitted"
            } else {
                "captured"
            });
        }
        fn submit_products(
            &mut self,
            history_advanced: bool,
        ) -> Option<crate::device::ProductSerial> {
            self.submitted(history_advanced);
            self.1.take()
        }
        fn memory(&self) -> Vec<crate::memory::MemoryHeld> {
            self.saw("memory");
            vec![crate::memory::MemoryHeld::unknown(
                "probe",
                "a probe holds nothing",
            )]
        }
    }

    #[test]
    fn a_table_reports_only_products_installed_by_this_submission() {
        let device = crate::device::DevicePool::new(16);
        for advanced in [true, false] {
            let first = device.publish("morning", 8);
            let latest = device.publish_unpooled();
            let seen = Seen::default();
            let mut list = FeatureTable::new(vec![
                Box::new(Probe(Arc::clone(&seen), Some(first.serial()))),
                Box::new(Probe(Arc::clone(&seen), Some(latest))),
                Box::new(Probe(Arc::clone(&seen), None)),
            ]);
            seen.lock().unwrap().clear();
            assert_eq!(list.submit_products(advanced), Some(latest));
            let hook = if advanced { "submitted" } else { "captured" };
            assert_eq!(seen.lock().unwrap().as_slice(), [hook; 3]);
            // Reusing the device in another scene cannot invalidate this one.
            let _other = device.publish("a different room", 8);
            assert_eq!(list.submit_products(advanced), None);
            assert_eq!(seen.lock().unwrap().as_slice(), [hook; 6]);
        }
    }

    /// Run `call` on the list and require that it reached the probe's `hook`.
    fn reaches<T>(seen: &Seen, hook: &'static str, call: impl FnOnce() -> T) -> T {
        seen.lock().expect("probe record").clear();
        let result = call();
        assert!(
            seen.lock().expect("probe record").contains(&hook),
            "FeatureTable did not forward `{hook}` to its member"
        );
        result
    }

    #[test]
    fn new_generation_rebuilds_every_member_even_after_a_post() {
        let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
            "new_generation_rebuilds_every_member_even_after_a_post",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &crate::capabilities::DeviceRestriction {
                features: Some(wgpu::Features::empty()),
                ..Default::default()
            },
        ) else {
            return;
        };
        pollster::block_on(async {
            let scene = crate::synthetic::SyntheticScene::grid(1).expect("scene");
            let first = crate::synthetic::PreparedSynthetic::prepare(&device, &queue, 1, &scene)
                .await
                .expect("first generation");
            let second = crate::synthetic::PreparedSynthetic::prepare(&device, &queue, 2, &scene)
                .await
                .expect("new generation");
            let old = first.scene_surface(&queue);
            let fresh = second.scene_surface(&queue);
            assert_ne!(old.generation, fresh.generation);
            let kept = Seen::default();
            let added = Seen::default();
            let place = FeaturePlace::default();
            let mut list = FeatureTable::new(vec![Box::new(Probe(Arc::clone(&kept), None))]);
            list.push_place(place.clone());
            list.rebuild(&old).expect("before the post");
            kept.lock().unwrap().clear();
            place
                .try_put(Some(Box::new(Probe(Seen::default(), None))))
                .expect("first post");
            list.stage_reprepare(None);
            let mut refresh = old.clone();
            refresh.rebuild = Rebuild::InPlace;
            list.rebuild(&refresh).expect("same surface");
            assert!(
                !kept.lock().unwrap().contains(&"rebuild"),
                "same-view refresh keeps a validated sibling"
            );

            // The very same generation and layout do not imply permission
            // to reuse members during an explicit attachment.
            place
                .try_put(Some(Box::new(Probe(Seen::default(), None))))
                .expect("attachment post");
            list.stage_reprepare(None);
            list.rebuild_for_attachment(&refresh).expect("reattach");
            assert!(kept.lock().unwrap().contains(&"rebuild"));
            kept.lock().unwrap().clear();

            place
                .try_put(Some(Box::new(Probe(Arc::clone(&added), None))))
                .expect("additional feature");
            list.stage_reprepare(None);
            list.rebuild(&fresh).expect("after the post");
            assert!(added.lock().unwrap().contains(&"rebuild"));
            assert!(
                kept.lock().unwrap().contains(&"rebuild"),
                "a post cannot carry generation one resources into generation two"
            );
        });
    }

    #[test]
    fn every_hook_reaches_a_member_behind_the_list() {
        let Some(crate::test_device::Opened { device, queue, .. }) = crate::test_device::open(
            "every_hook_reaches_a_member_behind_the_list",
            None,
            crate::capabilities::DeviceProfile::Portable,
            &crate::capabilities::DeviceRestriction {
                features: Some(wgpu::Features::empty()),
                ..Default::default()
            },
        ) else {
            return;
        };
        pollster::block_on(async {
            let scene = crate::synthetic::SyntheticScene::grid(1).expect("scene");
            let prepared = crate::synthetic::PreparedSynthetic::prepare(&device, &queue, 1, &scene)
                .await
                .expect("prepared");
            let seen = Seen::default();
            let mut list = FeatureTable::new(vec![Box::new(Probe(Arc::clone(&seen), None))]);
            let frame = prepared.contribution_frame([1, 1]);

            let passes = reaches(&seen, "passes", || list.passes());
            assert!(passes.upload && passes.compute);
            let held = reaches(&seen, "memory", || list.memory());
            assert_eq!(held[0].owner, "probe");
            reaches(&seen, "rebuild", || {
                list.rebuild(&prepared.scene_surface(&queue))
            })
            .expect("rebuild");

            let mut encoder =
                device.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
            reaches(&seen, "encode_upload", || {
                list.encode_upload(&mut encoder, &frame);
            });
            // A missing forward here falls silently to the default.
            assert!(reaches(&seen, "computes", || list.computes(&frame)));
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor::default());
                reaches(&seen, "encode_compute", || {
                    list.encode_compute(&mut pass, &frame);
                });
            }
            reaches(&seen, "encode_after_compute", || {
                list.encode_after_compute(&mut encoder);
            });
            let target = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("list probe target"),
                size: wgpu::Extent3d {
                    width: 4,
                    height: 4,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8Unorm,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let view = target.create_view(&wgpu::TextureViewDescriptor::default());
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("list probe draw"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations::default(),
                    })],
                    ..wgpu::RenderPassDescriptor::default()
                });
                reaches(&seen, "draw", || list.draw(&mut pass));
            }
            queue.submit([encoder.finish()]);
            reaches(&seen, "submitted", || list.submitted(true));
        });
    }
}

#[cfg(test)]
mod view_tests {
    use super::*;
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    struct Pane(FeatureSlot, Arc<AtomicU32>);

    impl RenderFeature for Pane {
        type ViewState = u32;
        fn capabilities(&self) -> FeatureCapabilities {
            FeatureCapabilities {
                slot: self.0,
                shadows: ShadowCapability::None,
                views: ViewSupport::Primary,
                ray_instances: false,
            }
        }
        fn exchange_view(&mut self, saved: &mut u32) {
            *saved = self.1.swap(*saved, Ordering::Relaxed);
        }
    }
    impl crate::contribution::FeatureDraw for Pane {}
    impl crate::contribution::FeatureLate for Pane {}
    impl crate::contribution::FeaturePicking for Pane {}
    impl crate::contribution::FeatureShadows for Pane {}
    impl crate::contribution::FeatureCameras for Pane {}
    impl crate::contribution::FeatureEffects for Pane {}
    impl crate::contribution::FeatureQuality for Pane {}
    impl FeatureEntry for Pane {
        fn rebuild(&mut self, _: &SceneSurface<'_>) -> Result<(), FrameError> {
            Ok(())
        }
        fn passes(&self) -> ContributionPasses {
            ContributionPasses::default()
        }
        fn encode_upload(&mut self, _: &mut wgpu::CommandEncoder, _: &ContributionFrame) {}
    }

    #[test]
    fn tables_flatten_and_replacing_water_invalidates_only_its_camera_histories() {
        let water = Arc::new(AtomicU32::new(10));
        let trees = Arc::new(AtomicU32::new(20));
        let mut table = FeatureTable::new(vec![
            Box::new(Pane(FeatureSlot::Woods, Arc::clone(&trees))),
            Box::new(FeatureTable::new(vec![Box::new(Pane(
                FeatureSlot::Water,
                Arc::clone(&water),
            ))])),
        ]);
        assert_eq!(table.position(FeatureSlot::Water), Some(1));
        assert_eq!(table.position(FeatureSlot::Woods), Some(0));
        let mut first = TableViews::default();
        let mut second = TableViews::default();
        table.exchange_view(&mut first);
        assert_eq!(water.swap(30, Ordering::Relaxed), 0);
        assert_eq!(trees.swap(40, Ordering::Relaxed), 0);
        table.exchange_view(&mut second);
        table.exchange_view(&mut first);
        assert_eq!(water.load(Ordering::Relaxed), 10);
        assert_eq!(trees.load(Ordering::Relaxed), 20);
        let fresh = Arc::new(AtomicU32::new(0));
        table.push(Box::new(Pane(FeatureSlot::Water, Arc::clone(&fresh))));
        assert_eq!(table.entries.len(), 2);
        table.exchange_view(&mut second);
        assert_eq!(fresh.load(Ordering::Relaxed), 0);
        assert_eq!(trees.load(Ordering::Relaxed), 40);
    }

    #[test]
    fn same_numbered_slot_in_another_table_cannot_claim_old_history() {
        let mut saved = TableViews::default();
        let old = Arc::new(AtomicU32::new(71));
        let mut first =
            FeatureTable::new(vec![Box::new(Pane(FeatureSlot::Water, Arc::clone(&old)))]);
        first.exchange_view(&mut saved);
        drop(first);

        let fresh = Arc::new(AtomicU32::new(18));
        let mut second =
            FeatureTable::new(vec![Box::new(Pane(FeatureSlot::Water, Arc::clone(&fresh)))]);
        second.exchange_view(&mut saved);
        assert_eq!(
            fresh.load(Ordering::Relaxed),
            0,
            "the second table needs a cold camera"
        );
        second.exchange_view(&mut saved);
        assert_eq!(
            fresh.load(Ordering::Relaxed),
            18,
            "the new camera still round trips"
        );
    }

    #[test]
    fn an_additional_place_cannot_install_a_second_water() {
        let place = FeaturePlace::default();
        place.put(Some(Box::new(Pane(FeatureSlot::Water, Arc::default()))));
        let mut table = FeatureTable::new(vec![Box::new(Pane(FeatureSlot::Water, Arc::default()))]);
        table.push_place(place);
        assert_eq!(
            table
                .entries
                .iter()
                .filter(|entry| entry.declared().slot == FeatureSlot::Water)
                .count(),
            1
        );
    }

    #[test]
    fn a_place_cannot_install_another_forwarding_table() {
        let place = FeaturePlace::default();
        place.put(Some(Box::new(FeatureTable::new(vec![Box::new(Pane(
            FeatureSlot::Water,
            Arc::default(),
        ))]))));
        let mut table = FeatureTable::default();
        table.push_place(place);
        assert!(
            !table
                .entries
                .iter()
                .any(|entry| (entry.as_ref() as &dyn std::any::Any).is::<FeatureTable>())
        );
    }

    #[test]
    fn refusing_a_mismatched_post_preserves_the_accepted_member() -> Result<(), FrameError> {
        use crate::contribution::FeatureQuality as _;
        let place = FeaturePlace::named(FeatureSlot::Rain);
        let mut table = FeatureTable::default();
        table.push_place(place.clone());
        let next = Arc::new(AtomicU32::new(32));
        place.try_put(Some(Box::new(Pane(FeatureSlot::Rain, Arc::clone(&next)))))?;
        assert!(
            place
                .try_put(Some(Box::new(Pane(FeatureSlot::Water, Arc::default()))))
                .is_err()
        );
        table.stage_reprepare(None);
        table.exchange_view(&mut TableViews::default());
        assert_eq!(next.load(Ordering::Relaxed), 0);
        assert!(table.position(FeatureSlot::Water).is_none());
        Ok(())
    }

    #[test]
    fn flattened_places_follow_their_slot_until_an_explicit_replacement() {
        use crate::contribution::FeatureQuality as _;
        let place = FeaturePlace::named(FeatureSlot::Rain);
        let mut inner = FeatureTable::default();
        inner.push_place(place.clone());
        let mut table = FeatureTable::new(vec![Box::new(inner)]);
        place.put(Some(Box::new(Pane(FeatureSlot::Rain, Arc::default()))));
        assert!(table.wants_reprepare());
        table.stage_reprepare(None);
        table.push(Box::new(Pane(FeatureSlot::Rain, Arc::default())));
        place.put(None);
        assert!(!table.wants_reprepare());
        assert_eq!(table.position(FeatureSlot::Rain), Some(0));
    }
}
