//! Protocol for installing, preparing and drawing a feature. The table and
//! individual render passes depend on these contracts, independently of one another.
#[cfg(not(target_arch = "wasm32"))]
use super::views::SecondaryView;
use super::{
    effect::{declaration::EffectGraph, draw::EffectDrawTarget},
    frame::{ContributionFrame, ContributionPasses, SceneDrawStage, SpriteContributionSurface},
    observation::{ForwardIdentityDemand, ForwardIdentityGrant, ForwardObservationRefusal},
    rays::RayInstances,
    shadow::{SecondaryShadowCascade, bounds::ShadowBounds, changes::CasterChanges},
    surface::SceneSurface,
    view_state::FeatureViews,
    views::{SecondaryViewFrame, SecondaryViewSlot},
};
use crate::resources::quality::{QualityError, QualityInvalidation, QualityKnob};
#[cfg(not(target_arch = "wasm32"))]
use std::any::Any;

impl crate::timing::ContributionOwners {
    pub(crate) fn of(feature: &dyn FeatureEntry, graph: &EffectGraph) -> Self {
        Self::collect(
            feature.secondary_views_enabled(),
            graph.passes.len(),
            graph.after_opaque.len(),
            |pass| feature.pass_owners(pass),
        )
    }
}

/// Worker-side binding of replacement secondary view attachments, in slot order.
#[cfg(not(target_arch = "wasm32"))]
pub type SecondaryResizeJob = Box<
    dyn FnOnce(&[SecondaryView]) -> Result<SecondaryResize, crate::error::frame::FrameError> + Send,
>;

#[cfg(not(target_arch = "wasm32"))]
type PublishSecondary = Box<dyn FnOnce(&mut dyn Any) + Send>;

/// Worker-side bindings for a new scene extent. Secondary handles are
/// supplied when the scene's secondary attachments also change.
#[cfg(not(target_arch = "wasm32"))]
pub type ExtentResizeJob = Box<
    dyn FnOnce(Option<&[SecondaryView]>) -> Result<SecondaryResize, crate::error::frame::FrameError>
        + Send,
>;

/// Prepared contribution bindings and the graph they will record into.
#[cfg(not(target_arch = "wasm32"))]
pub struct SecondaryResize {
    pub(crate) graph: EffectGraph,
    pub(crate) draw_targets: std::collections::BTreeMap<usize, EffectDrawTarget>,
    publish: PublishSecondary,
}

#[cfg(not(target_arch = "wasm32"))]
impl SecondaryResize {
    /// Pair the replacement graph with the pointer swaps that install its
    /// bindings in the contribution. Publication must not create GPU resources.
    ///
    /// # Panics
    /// Publication panics if the job returned a replacement for a different
    /// contribution type than the owner that created the job.
    pub fn new<T: FeatureEntry>(
        graph: EffectGraph,
        publish: impl FnOnce(&mut T) + Send + 'static,
    ) -> Self {
        Self {
            graph,
            draw_targets: std::collections::BTreeMap::new(),
            publish: Box::new(move |owner| {
                publish(owner.downcast_mut::<T>().expect("secondary view owner"));
            }),
        }
    }

    /// Include the prepared views the replacement will publish for its simulate draws.
    #[must_use]
    pub fn with_effect_draw_targets(
        mut self,
        targets: impl IntoIterator<Item = (usize, EffectDrawTarget)>,
    ) -> Self {
        self.draw_targets.extend(targets);
        self
    }

    pub(crate) fn publish(self, owner: &mut dyn FeatureEntry) -> EffectGraph {
        (self.publish)(owner);
        self.graph
    }
}

/// Prepared 3D contribution resources and the declarations they will install.
#[cfg(not(target_arch = "wasm32"))]
pub struct ContributionCandidate {
    pub(crate) passes: ContributionPasses,
    pub(crate) graph: EffectGraph,
    owners: Option<crate::timing::ContributionOwners>,
    commit: PublishSecondary,
    pub(crate) initialization: Vec<wgpu::CommandBuffer>,
    pub(crate) draw_targets: std::collections::BTreeMap<usize, EffectDrawTarget>,
}

#[cfg(not(target_arch = "wasm32"))]
impl ContributionCandidate {
    /// Stage declarations and an infallible installation on the member that prepared them.
    /// The installation must not create GPU resources.
    ///
    /// # Panics
    /// Installation panics if given a member of a different type.
    pub fn new<T: FeatureEntry>(
        passes: ContributionPasses,
        graph: EffectGraph,
        commit: impl FnOnce(&mut T) + Send + 'static,
    ) -> Self {
        Self {
            passes,
            graph,
            owners: None,
            initialization: Vec::new(),
            draw_targets: std::collections::BTreeMap::new(),
            commit: Box::new(move |owner| {
                commit(
                    owner
                        .downcast_mut::<T>()
                        .expect("contribution candidate owner"),
                );
            }),
        }
    }

    /// Add one-time initialization that writes only this candidate's own resources.
    /// The host submits this work inside the preparation attempt's GPU error scopes.
    #[must_use]
    pub fn with_initialization(mut self, commands: Vec<wgpu::CommandBuffer>) -> Self {
        self.initialization.extend(commands);
        self
    }

    /// Include the prepared views the candidate will publish for its declared simulate draws.
    #[must_use]
    pub fn with_effect_draw_targets(
        mut self,
        targets: impl IntoIterator<Item = (usize, EffectDrawTarget)>,
    ) -> Self {
        self.draw_targets.extend(targets);
        self
    }

    /// Forward a wrapped member's candidate through an adapter.
    #[must_use]
    pub fn map_owner<T: FeatureEntry, M: FeatureEntry>(
        self,
        member: impl FnOnce(&mut T) -> &mut M + Send + 'static,
    ) -> Self {
        let Self {
            passes,
            graph,
            owners,
            commit,
            initialization,
            draw_targets,
        } = self;
        Self::new(passes, graph, move |owner| commit(member(owner)))
            .with_owners(owners)
            .with_initialization(initialization)
            .with_effect_draw_targets(draw_targets)
    }

    pub(crate) fn with_owners(mut self, owners: Option<crate::timing::ContributionOwners>) -> Self {
        self.owners = owners;
        self
    }

    pub(crate) fn owners(&self, source: &dyn FeatureEntry) -> crate::timing::ContributionOwners {
        self.owners
            .clone()
            .unwrap_or_else(|| crate::timing::ContributionOwners::of(source, &self.graph))
    }

    pub(crate) fn commit(self, owner: &mut dyn FeatureEntry) {
        (self.commit)(owner);
    }
}

/// The opaque, shaded and forward-identity draws of a feature.
pub trait FeatureDraw: FeatureViews {
    /// What a tool calls this effect when it has to name one: its type, without what it is generic
    /// over.
    fn name(&self) -> &'static str {
        let whole = std::any::type_name::<Self>();
        whole.split_once('<').map_or(whole, |(name, _)| name)
    }

    /// Legacy drawing stages this contribution needs. Pure upload/simulate
    /// contributions declare an empty list and implement [FeatureEntry::rebuild_2d].
    fn draw_stages(&self) -> Vec<SceneDrawStage> {
        vec![SceneDrawStage::Opaque]
    }

    /// Draw at the end of the forward pass. Groups 0, 1 and 3 are the scene's. The default
    /// draws nothing.
    fn draw(&self, _pass: &mut wgpu::RenderPass<'_>) {}

    /// Whether this contribution supports the four-target forward identity draw.
    ///
    /// A contribution declaring no [`SceneDrawStage::Opaque`] draws needs no identity variant
    /// and returns `true` by default. An opaque contribution defaults to unsupported (`false`)
    /// until it opts in and prepares a four-target pipeline from [`SceneSurface::forward_identity`].
    fn supports_forward_identity(&self) -> bool {
        !self.draw_stages().contains(&SceneDrawStage::Opaque)
    }

    /// Report the codes needed by this contribution for the selected main view's
    /// forward identity draw, pushing one entry per participating opaque contributor
    /// in draw order. Non-opaque contributors push nothing.
    fn collect_forward_identity_demands(
        &self,
        _frame: &ContributionFrame,
        _demands: &mut Vec<ForwardIdentityDemand>,
    ) {
    }

    /// Receive the disjoint code ranges assigned for this frame's forward identity draw,
    /// consuming from the front of `grants` in the same order as
    /// [`Self::collect_forward_identity_demands`]. Non-participating contributors consume nothing.
    ///
    /// # Errors
    /// Returns [`ForwardObservationRefusal::InvalidCodeGrant`] if the grant slice does not
    /// match this contribution's demand or contains an invalid code range.
    fn apply_forward_identity_grants(
        &mut self,
        _grants: &mut &[ForwardIdentityGrant],
    ) -> Result<(), ForwardObservationRefusal> {
        Ok(())
    }

    /// Clear any tentative per-frame identity code grant before an ordinary draw or after refusal.
    fn clear_forward_identity_grants(&mut self) {}

    /// Draw opaque geometry into the four-target forward identity continuation pass.
    ///
    /// Groups 0, 1 and 3 are the scene's, matching [`Self::draw`]. Called once in place of
    /// [`Self::draw`] on an admitted identity frame.
    fn draw_with_identity(&self, _pass: &mut wgpu::RenderPass<'_>) {}

    /// The scene's own rows that wear a game's surface shader, as they stand in the picture that
    /// [`FeatureEntry::encode_upload`] is about to be asked for. The scene draws none of them itself: whoever
    /// [`SceneSurface::surfaces`] was lent to draws them, and their shadows where the shader has holes
    /// or moves its points.
    fn place_shaded(&mut self, _rows: &[crate::synthetic::surfaces::ShadedRow]) {}

    /// Whether [`Self::draw_shaded`] draws anything in this picture.
    fn shades(&self) -> bool {
        false
    }

    /// Draw what wears a game's surface shader, into the images of
    /// [`SurfaceStage::TARGETS`](crate::synthetic::surfaces::SurfaceStage::TARGETS). The scene's view is
    /// at group 0.
    fn draw_shaded(&self, _pass: &mut wgpu::RenderPass<'_>) {}

    /// The systems whose work `pass` records. The default is unknown, so a
    /// contribution that does not name its systems is charged to unassigned time
    /// rather than guessed from a pass label or timing bucket.
    fn pass_owners(&self, _pass: crate::timing::ContributedPass) -> crate::timing::PassOwners {
        crate::timing::PassOwners::unknown()
    }
}

/// Work against the completed opaque picture and its retained attachments.
pub trait FeatureLate: FeatureViews {
    /// Whether a late compute, skippable render or pre-tone pass runs, asked after upload.
    fn after_opaque_runs(&self, _index: usize, _frame: &ContributionFrame) -> bool {
        true
    }
    /// Record a declared late compute pass. The renderer binds the view at group 0 and
    /// requested scene inputs at group 1. Owned outputs and history sides are prebound by
    /// the effect; mark a history produced only after recording its whole-output writer.
    fn encode_after_opaque(
        &mut self,
        _index: usize,
        _pass: &mut wgpu::ComputePass<'_>,
        _frame: &ContributionFrame,
    ) {
    }
    /// Record copies from a late compute pass into effect-owned readback buffers.
    /// Called only for a recorded pass, on its tentative encoder after the compute pass ends.
    fn encode_after_opaque_readback(&mut self, _index: usize, _encoder: &mut wgpu::CommandEncoder) {
    }
    /// Draw a declared late pass. The renderer binds the view at group 0 and requested
    /// inputs at group 1. Scene composition writes linear colour, unjittered pixel
    /// motion (previous minus current), and reactive coverage. Invalid motion is
    /// `(65504, 65504)`. A pre-tone diagnostic writes only resolved linear colour.
    fn draw_after_opaque(
        &self,
        _index: usize,
        _pass: &mut wgpu::RenderPass<'_>,
        _frame: &ContributionFrame,
    ) {
    }
}

/// Owners, geometry and bounds for a differential pick.
pub trait FeaturePicking: FeatureDraw + FeatureLate {
    /// Draw the forward pass's things again for a [pick](crate::pick), each on its own.
    ///
    /// The scene's groups 0, 1 and 3 are bound as for [`FeatureDraw::draw`], and everything still holds the
    /// frame that was just submitted. The default gives the whole contribution as one thing.
    fn draw_picked(&self, picked: &mut crate::pick::PickPass<'_, '_>) {
        if self.draw_stages().contains(&SceneDrawStage::Opaque) {
            let system = system_of(
                &self.pass_owners(crate::timing::ContributedPass::Opaque),
                self.name(),
            );
            picked.thing(crate::pick::Thing::System(system), |pass| self.draw(pass));
        }
    }

    /// The things that one after-opaque pass draws and that a [pick](crate::pick) at `view` may
    /// find, in the order they are drawn. The default gives the pass as one thing.
    fn late_things(
        &self,
        index: usize,
        _view: &crate::pick::PickView,
        _frame: &ContributionFrame,
    ) -> Vec<crate::pick::Thing> {
        let owners = self.pass_owners(crate::timing::ContributedPass::AfterOpaque(index));
        vec![crate::pick::Thing::System(system_of(&owners, self.name()))]
    }

    /// Draw one of [`Self::late_things`] alone, as [`FeatureLate::draw_after_opaque`] draws them all.
    fn draw_late_thing(
        &self,
        index: usize,
        _thing: &crate::pick::Thing,
        pass: &mut wgpu::RenderPass<'_>,
        frame: &ContributionFrame,
    ) {
        self.draw_after_opaque(index, pass, frame);
    }

    /// The box in the world that one of this contribution's pieces fills, in the last frame.
    fn thing_bounds(&self, _thing: &crate::pick::Thing) -> Option<ShadowBounds> {
        None
    }
}

/// Shadow casters, ambient receivers and geometry supplied for ray tracing.
pub trait FeatureShadows: FeatureViews {
    /// Whether this contribution asks the scene to prepare radiance at a hit.
    ///
    /// When admitted, [`SceneSurface::ray_hit_radiance`] returns the layout and
    /// WGSL library (paired at group 0 with
    /// [`SceneSurface::environment_products_with_cloud`] or
    /// [`SceneSurface::environment_products_for_receiver`]), and after-opaque
    /// passes read the current frame's bind group from
    /// [`HitRadianceProducts::group`](crate::contribution::HitRadianceProducts::group). Where rays cannot run, the request
    /// resolves to off and this contribution is still prepared without it.
    fn requests_ray_hit_radiance(&self) -> bool {
        false
    }

    /// Offer every opaque placement this contribution holds for this recording,
    /// including off-camera placements and geometry outside all shadow passes.
    /// Called only with one of the scene's two ray demands, after staged uploads and
    /// before the scene structure is built. Offer the same mesh and transform the frame
    /// draws, including a tentative publication switch, in stable placement order.
    /// The mesh must belong to this device generation and have a build recorded
    /// by this point. Metal does not hold the scene structure back for a build of the same
    /// submission, so a mesh that must count in its first picture is offered when its build
    /// is done. The default offers no instances.
    fn ray_instances(&self, _instances: &mut RayInstances<'_>) {}

    /// Replay the same opaque draws in the optional ambient receiver pass.
    /// Forward-only or translucent contributions may leave this empty.
    fn draw_ambient_receivers(&self, _pass: &mut wgpu::RenderPass<'_>) {}

    /// Bounds of the opaque casters selected by this frame's upload recording.
    /// The selection must stay fixed through both cascade draws and forward.
    fn shadow_bounds(&self) -> Option<ShadowBounds> {
        None
    }

    /// Say which casters do not stand where the last [submitted](FeatureEntry::submitted) picture drew
    /// them. Asked once for each recording, after its uploads.
    ///
    /// The Sun's maps are kept between pictures and drawn again only where a caster moved, so a
    /// contribution that answers this pays for its shadows only while something in it moves. The
    /// default says that anything may have moved, which draws every map whole in every picture.
    ///
    /// A capture draws every map whole, and so does the picture after it, whatever is said here. So a
    /// contribution may commit its casters in every [`FeatureEntry::submitted`], or only in one that
    /// advanced the history.
    fn caster_changes(&self, changes: &mut CasterChanges) {
        if self.shadow_bounds().is_some() {
            changes.everything();
        }
    }

    /// Append the selected casters to a cascade pass with its view bound at group 0.
    fn draw_shadow(&self, _pass: &mut wgpu::RenderPass<'_>) {}

    /// Append main casters for this exact fitted Sun layer. Legacy casters
    /// keep the existing callback unless they opt into CPU layer culling.
    fn draw_main_shadow(&self, _cascade: &SecondaryShadowCascade, pass: &mut wgpu::RenderPass<'_>) {
        self.draw_shadow(pass);
    }

    /// The boxes of this frame's casters that it draws round a lamp and offers to no ray: people,
    /// cloth, a tree in the wind. Where the scene's rays shade its lamps, faces are drawn only round
    /// those that reach one of these.
    fn casters_beyond_rays(&self, _boxes: &mut Vec<ShadowBounds>) {}

    /// Append the casters one face of the cube round a lamp may see, with its view bound at
    /// group 0. Draw with pipelines made for [`SceneSurface::lamp_shadow`]: the view is a
    /// perspective, and `face` bounds what it sees. A device that traces no rays asks for some
    /// forty faces a picture. One that does asks only round a lamp that reaches a
    /// [caster no ray meets](Self::casters_beyond_rays), and then for those alone
    /// ([`SecondaryShadowCascade::beyond_rays`]). A contribution that leaves this empty lets the
    /// lamps shine through what it draws there.
    fn draw_lamp_shadow(&self, _face: &SecondaryShadowCascade, _pass: &mut wgpu::RenderPass<'_>) {}

    /// Whether the last [`Self::draw_main_shadow`] call encoded any draw. A Sun layer
    /// that received no draw is timed as cleared: tile-based GPUs write no valid
    /// timestamps for a pass without draws. The default assumes a contribution
    /// with caster bounds draws into every layer; one that culls per layer in
    /// [`Self::draw_main_shadow`] reports what it actually drew.
    fn main_shadow_drew(&self) -> bool {
        self.shadow_bounds().is_some()
    }
}

/// Secondary camera requests, visible draws and staged extent changes.
pub trait FeatureCameras: FeatureViews {
    /// Whether this contribution needs replacement resources before rendering at this capacity.
    /// The default reuses size-independent resources across scene resizes.
    fn needs_render_capacity(&self, _extent: [u32; 2]) -> bool {
        false
    }

    /// Opt opaque geometry into secondary views. The default receives no
    /// pipeline surfaces and records no extra upload, caster or opaque draw.
    fn secondary_views_enabled(&self) -> bool {
        false
    }
    /// Camera inputs after all ordinary uploads have asked for their slots.
    /// Stage per-view culling here; run it in the existing contribution compute
    /// callback. The list is empty when every slot is idle.
    fn encode_secondary_upload(
        &mut self,
        _encoder: &mut wgpu::CommandEncoder,
        _frame: &ContributionFrame,
        _views: &[SecondaryViewFrame],
    ) {
    }
    /// Whether this camera sees any surfaces made by a game's shaders.
    fn shades_secondary(&self, _index: usize) -> bool {
        false
    }
    /// Make this camera's surfaces, with its own view bound like the main camera at group 0.
    /// The lighting group stays empty. The opaque pass will light all these surfaces together.
    fn draw_secondary_shaded(&self, _index: usize, _pass: &mut wgpu::RenderPass<'_>) {}
    /// Draw opaque geometry with the view's groups 0 and 1 already bound.
    /// Build pipelines from the corresponding prepared secondary surface.
    fn draw_secondary(&self, _index: usize, _pass: &mut wgpu::RenderPass<'_>) {}
    /// Draw this view's Sun casters with its caster view at group 0 and the
    /// scene's instance/history group 1 bound. Only opted-in producers run.
    fn draw_secondary_shadow(
        &self,
        _index: usize,
        _cascade: &SecondaryShadowCascade,
        _pass: &mut wgpu::RenderPass<'_>,
    ) {
    }
    /// Fixed slot declarations for this contribution. These are admitted and
    /// prepared before `rebuild`; their handles are on `SceneSurface`.
    /// Returning no slots retains the original shaders, resources and graph.
    fn secondary_view_slots(&self) -> Vec<SecondaryViewSlot> {
        Vec::new()
    }

    /// Snapshot the inputs for rebinding owned secondary views on a preparation
    /// thread. Only slot owners need a job. The old bindings stay live until
    /// the host publishes the candidate on the render owner.
    /// # Errors
    /// Refuses a contribution that owns slots but cannot prepare replacements.
    #[cfg(not(target_arch = "wasm32"))]
    fn secondary_resize_job(
        &self,
    ) -> Result<Option<SecondaryResizeJob>, crate::error::frame::FrameError> {
        if self.secondary_view_slots().is_empty() {
            Ok(None)
        } else {
            Err(crate::error::frame::FrameError::InvalidState(
                "contribution has no detached secondary view preparation",
            ))
        }
    }
    /// Snapshot the extent-dependent resources to replace on the worker.
    /// # Errors
    /// Refuses a resize that cannot be prepared without touching live state.
    #[cfg(not(target_arch = "wasm32"))]
    fn extent_resize_job(
        &self,
        extent: [u32; 2],
        resize_secondary: bool,
    ) -> Result<Option<ExtentResizeJob>, crate::error::frame::FrameError> {
        if self.needs_render_capacity(extent) {
            return Err(crate::error::frame::FrameError::InvalidState(
                "contribution has no detached render capacity preparation",
            ));
        }
        if !resize_secondary {
            return Ok(None);
        }
        Ok(self.secondary_resize_job()?.map(|job| {
            let resize: ExtentResizeJob =
                Box::new(move |views| job(views.expect("replacement secondary views")));
            resize
        }))
    }
}

/// The member-local pass graph and its separate tick and frame submissions.
pub trait FeatureEffects: FeatureViews {
    /// Real resources and named simulate passes, prepared before the first frame.
    fn effect_graph(&self) -> EffectGraph {
        EffectGraph::default()
    }

    /// Whether this tick pass holds unexpired posts and has capacity to record them.
    fn tick_has_work(&self, _index: usize) -> bool {
        false
    }

    /// Stage the posts for this recording only. Leave them queued until submission.
    fn encode_tick_upload(
        &mut self,
        _index: usize,
        _encoder: &mut wgpu::CommandEncoder,
        _tick_duration: std::time::Duration,
    ) {
    }

    /// Record compute for the staged posts, reading only committed frame state.
    fn encode_tick(&mut self, _index: usize, _pass: &mut wgpu::ComputePass<'_>) {}

    /// Record the staged posts' result copies into the effect's own readbacks.
    fn encode_tick_readback(&mut self, _index: usize, _encoder: &mut wgpu::CommandEncoder) {}

    /// Commit the listed passes' posts and start their asynchronous maps.
    /// Rebuild must invalidate pending results from a replaced device generation.
    fn tick_submitted(&mut self, _passes: &[usize]) {}

    /// Whether a named simulate pass records work, asked after upload.
    fn effect_runs(&self, _index: usize, _frame: &ContributionFrame) -> bool {
        true
    }

    /// Record a named simulate pass. Pipelines and both history bindings already exist.
    fn encode_effect(
        &mut self,
        _index: usize,
        _pass: &mut wgpu::ComputePass<'_>,
        _frame: &ContributionFrame,
    ) {
    }

    /// Return the colour view and clear value prepared for a simulate draw.
    fn effect_draw_target(&self, _index: usize) -> Option<&EffectDrawTarget> {
        None
    }

    /// Record a simulate draw in the executor's open pass. Use [FeatureEntry::submitted] to commit state.
    fn draw_effect(
        &mut self,
        _index: usize,
        _pass: &mut wgpu::RenderPass<'_>,
        _frame: &ContributionFrame,
    ) {
    }

    /// Record copies of a named simulate compute pass into its own readback buffers.
    /// Called only for a recorded pass, on the same tentative encoder.
    fn encode_effect_readback(&mut self, _index: usize, _encoder: &mut wgpu::CommandEncoder) {}
}

/// Quality limits, Sun-path ownership and staged preparation changes.
pub trait FeatureQuality: FeatureViews {
    /// Runtime controls available to a caller without effect-specific knowledge.
    fn quality_knobs(&self) -> Vec<QualityKnob> {
        Vec::new()
    }
    /// Stage a named control for the next frame boundary.
    /// # Errors
    /// Refuses unknown names and values outside the declared range.
    fn set_quality_knob(&mut self, name: &str, _value: u32) -> Result<(), QualityError> {
        Err(QualityError::UnknownKnob { name: name.into() })
    }
    /// Apply staged values before frame preparation. Effects reset their own state here.
    /// A view-history result also asks the host to invalidate reconstruction.
    fn commit_quality_knobs(&mut self) -> QualityInvalidation {
        QualityInvalidation::None
    }
    /// Whether the contribution asks to be re-prepared before the next frame, because what it
    /// declares has changed, as a quality preset does. The host re-prepares it along the path
    /// a visual republication takes and resets reconstruction history.
    fn wants_reprepare(&self) -> bool {
        false
    }
    /// Whether this feature owns the sunlight field when it is replaced.
    fn owns_sun_path(&self) -> bool {
        false
    }

    /// Commit pending presentation choices before the host reads view declarations.
    /// A registered Sun-path producer can enable or disable its field here. The host
    /// prepares the matching lighting layout before rebuilding members.
    fn stage_reprepare(&mut self, _sun_path: Option<&mut crate::sun_path::SunPathProvider>) {}
    /// Poll dependencies that must be restored before the first view after a live
    /// re-preparation. Returning false holds the previous picture, never the world.
    fn reprepare_ready(&mut self) -> bool {
        true
    }
}

/// An installed feature. Preparation, upload and submission belong to the same owner. Each
/// additional protocol has a separate trait. The feature table must implement every hook,
/// including optional ones.
pub trait FeatureEntry:
    FeaturePicking + FeatureShadows + FeatureCameras + FeatureEffects + FeatureQuality
{
    /// Whether this member can prepare beside its accepted state, which stays on screen if the new
    /// scene fails. A member that cannot is prepared again in place, after the scene is replaced.
    /// Both draw with rays.
    #[cfg(not(target_arch = "wasm32"))]
    fn supports_candidate_preparation(&self) -> bool {
        false
    }

    /// Create a traced or Maps candidate using the declared secondary view slots.
    /// Until installation, writes must be confined to resources owned by the candidate.
    ///
    /// # Errors
    /// Returns a preparation fault or the default refusal for a legacy member.
    #[cfg(not(target_arch = "wasm32"))]
    fn prepare_candidate(
        &self,
        _surface: &SceneSurface<'_>,
    ) -> Result<ContributionCandidate, crate::error::frame::FrameError> {
        Err(crate::error::frame::FrameError::InvalidState(
            "contribution does not support candidate preparation",
        ))
    }

    /// Name a configured input that the contribution must refuse in a 2D scene.
    fn sprite_stage_refusal(&self) -> Option<String> {
        None
    }

    /// Prepare generation-bound upload/simulate resources for a sprite scene.
    /// # Errors
    /// Refuses a contribution that cannot prepare with the supplied capabilities.
    fn rebuild_2d(
        &mut self,
        _surface: &SpriteContributionSurface<'_>,
    ) -> Result<(), crate::error::frame::FrameError> {
        Err(crate::error::frame::FrameError::Render(
            crate::error::RenderError::UnsupportedSpriteContribution,
        ))
    }

    /// The graph passes this contribution records into; constant for its lifetime.
    fn passes(&self) -> ContributionPasses;

    /// (Re)create generation-bound pipelines and resources for `surface`.
    /// Effects keep their epoch and state on a same-generation rebuild when their own descriptors
    /// are unchanged; device replacement starts a fresh epoch.
    ///
    /// # Errors
    /// A description of why this contribution cannot draw into the surface; the host then
    /// detaches it and leaves the scene unchanged.
    fn rebuild(
        &mut self,
        surface: &SceneSurface<'_>,
    ) -> Result<(), crate::error::frame::FrameError>;

    /// Prepare resources during explicit host attachment, retaining a classified failure
    /// when the contribution can distinguish scene input from GPU preparation.
    /// # Errors
    /// Refuses a contribution that cannot draw into the current scene.
    fn rebuild_for_attachment(
        &mut self,
        surface: &SceneSurface<'_>,
    ) -> Result<(), crate::error::frame::FrameError> {
        self.rebuild(surface)
    }

    /// Record tentative bounded copies in the `contribution upload` pass.
    fn encode_upload(&mut self, encoder: &mut wgpu::CommandEncoder, frame: &ContributionFrame);

    /// Whether [`Self::encode_compute`] records any dispatch this frame (asked after
    /// [`Self::encode_upload`]). When false the timed pass is not begun, so the frame reports no
    /// contribution time instead of an empty pass some backends leave without timestamps.
    /// The default records no dispatch.
    fn computes(&self, _frame: &ContributionFrame) -> bool {
        false
    }

    /// Record work in the timed `contribution compute` pass, after this frame's upload. Called
    /// only when [`Self::computes`] returned true this frame. The default records nothing.
    fn encode_compute(&mut self, _pass: &mut wgpu::ComputePass<'_>, _frame: &ContributionFrame) {}

    /// Record copies that must follow this frame's compute (for example a counter readback);
    /// still before forward and still tentative. The default records nothing.
    fn encode_after_compute(&mut self, _encoder: &mut wgpu::CommandEncoder) {}

    /// The encoder holding this frame's recording was submitted: commit it. `history_advanced`
    /// is false for a capture, which renders without making itself the scene's previous frame.
    /// This is where a contribution commits what [`Self::encode_upload`] staged; the default
    /// has nothing to commit.
    fn submitted(&mut self, _history_advanced: bool) {}

    /// Commit this recording as in [`Self::submitted`] and return the latest
    /// product this submission installed that can change indirect light.
    /// Return `None` on an ordinary frame, including an upload still in progress.
    /// The host calls this once in place of [`Self::submitted`].
    fn submit_products(&mut self, history_advanced: bool) -> Option<crate::device::ProductSerial> {
        self.submitted(history_advanced);
        None
    }

    /// GPU memory this contribution holds, under the name of what it draws, for a tool that asks
    /// where memory went. The default says that it keeps no account, under the names its passes
    /// have in [`FeatureDraw::pass_owners`], or else its type's.
    fn memory(&self) -> Vec<crate::memory::MemoryHeld> {
        let named = self.pass_owners(crate::timing::ContributedPass::Upload);
        let owner = if named.systems().is_empty() {
            let whole = std::any::type_name::<Self>();
            let plain = whole.split('<').next().unwrap_or(whole);
            plain.rsplit("::").next().unwrap_or(plain).to_owned()
        } else {
            named.systems().join(", ")
        };
        vec![crate::memory::MemoryHeld::unknown(
            owner,
            "this part of the scene keeps no account of its memory",
        )]
    }
}

/// What a tool calls the system behind a pass: its first owner, or the module that draws it.
fn system_of(owners: &crate::timing::PassOwners, name: &str) -> std::sync::Arc<str> {
    let module = name.split("::").next().unwrap_or(name);
    owners
        .systems()
        .first()
        .cloned()
        .unwrap_or_else(|| module.split('_').collect::<Vec<_>>().join("-").into())
}
