//! Seam for engine modules that simulate and draw inside the prepared scene.
//!
//! A contribution (for example cooked meshes and volumes from `thrum-asset-gpu`) never owns a
//! device, queue, submission, lighting mode or frame clock. It records into the scene's own frame
//! graph and may declare tick passes that answer the game independently of a view:
//!
//! 1. [`FeatureEntry::rebuild`] whenever a scene is prepared or replaced (visual
//!    republication or device reconstruction), with a read-only [`SceneSurface`]. Generation-bound
//!    resources restart on a new generation. Effects retain owned state on a same-generation
//!    rebuild unless their descriptors changed.
//! 2. `contribution upload`, a graph Copy pass before forward, calls
//!    [`FeatureEntry::encode_upload`] for bounded staged copies in the frame's encoder.
//! 3. `contribution compute`, a timed graph Compute pass after the upload and before forward,
//!    calls [`FeatureEntry::encode_compute`] (for example GPU culling).
//! 4. The forward pass calls [`FeatureDraw::draw`] after the scene's own geometry, with the
//!    scene's view (group 0), light (group 1) and instance (group 3) bind groups still set.
//! 5. Declared [`AfterOpaquePass`] callbacks draw after sky and stars, before temporal inputs
//!    and tone. Depth and the shared refraction source are independent requests.
//! 6. [`FeatureEntry::submitted`] after the frame's encoder is submitted.
//! 7. Declared [`TickPass`] callbacks record separately, before any view of the advance.
//!    They read only committed frame state and write only their own query resources.
//!    [`FeatureEffects::tick_submitted`] starts publication after the host submits.
//!
//! **Recording is not publication.** A frame may be encoded and then discarded (no drawable, a
//! timing or encode failure). Everything recorded in steps 2–5 is tentative: a contribution must
//! commit upload progress, residency, history validity and readback state only in
//! [`FeatureEntry::submitted`], and restart from its last committed state at the next
//! upload. Hosts call `submitted` exactly once per submitted encoder and never for a discarded one.
//!
//! Lighting has one authority. A contribution that shades opaque surfaces compiles the scene's own
//! shader source with its own vertex entry appended and uses the scene's fragment entry, so it
//! receives exactly the scene's Sun, sky, local lights, shadows, reflections and aerial perspective.
//! The source and layouts are an internal, versioned module seam, not a stable WGSL ABI.
//!
//! Opaque casters can contribute bounds and draws to the scene’s existing Sun cascades.
//!
//! [`FeatureTable`] composes members in game-selected order without changing the legacy
//! upload, compute, shadow or opaque callbacks. An effect additionally returns an [`EffectGraph`]
//! of real resource descriptors and named simulate passes. Resource owner identities are local to
//! each member. The graph validates the declarations against the prepared generation's capability
//! record; physical resources and both sides' bind groups are created by the member in `rebuild`.
//! A named simulate pass computes with [`FeatureEffects::encode_effect`] or draws into one
//! cleared mip and layer of its own colour texture with [`FeatureEffects::draw_effect`]. The
//! executor opens the prepared view before the Sun and opaque passes and controls load, store and
//! timing. A skippable draw targets retained state, and its owner runs it on the first frame of
//! each epoch. A runtime skip creates no graph or pipeline.
//! Detached capture reuses persistent draw outputs and reruns transient draws. Any storage
//! written by the draw must share its colour attachment's transient or retained lifetime.
//!
//! [`EffectState`] implements the tentative protocol for an effect's clock, anchor and independent
//! history sides. Start each upload with `begin`; a reset is a full write of every producer and
//! time-sliced output. Mark a pair `produced` only after recording its whole-output producer.
//! Consumers resolve [`HistoryBinding::Result`] after the producer, including on skipped frames.
//! Call `submitted` only from the contribution's submission callback. A discarded encoder must
//! leave this bookkeeping alone; the next `begin` replaces its tentative recording. Captures use
//! [`EffectTime::capture`] and run no state producer. Physical ping-pong addressing remains the
//! effect's shader responsibility; the diagnostic uses a world-addressed periodic integer field.

mod casters;
mod list;
pub use crate::features::capabilities::{
    FeatureCapabilities, FeatureSlot, LampShadow, ShadowCapability, ViewSupport,
};
pub use crate::features::effect::access::{EffectAccess, EffectCadence};
pub use crate::features::effect::after_opaque::{
    AfterOpaqueImages, AfterOpaqueKind, AfterOpaquePass,
};
pub use crate::features::effect::declaration::{
    EffectGraph, EffectPass, SunPathResources, TickPass, ViewVolumeResources,
};
pub use crate::features::effect::draw::EffectDrawTarget;
#[cfg(not(target_arch = "wasm32"))]
pub use crate::features::entry::{
    ContributionCandidate, ExtentResizeJob, SecondaryResize, SecondaryResizeJob,
};
pub use crate::features::entry::{
    FeatureCameras, FeatureDraw, FeatureEffects, FeatureEntry, FeatureLate, FeaturePicking,
    FeatureQuality, FeatureShadows,
};
pub use crate::features::frame::{
    ContributionFrame, ContributionPasses, SceneDrawStage, SpriteContributionSurface,
};
pub use crate::features::observation::{
    ForwardIdentityDemand, ForwardIdentityGrant, ForwardIdentityPrimitiveKey,
    ForwardIdentitySurface, ForwardObservationRefusal,
};
pub use crate::features::rays::{
    DEFAULT_REFLECTION_COLOUR, RAY_MASK_CAST_SHADOW, RAY_MASK_OCCLUDE_AMBIENT, RAY_MASK_OPAQUE,
    RAY_MASK_REFLECTED, RAY_OF_CARRIER, RayInstances,
};
pub use crate::features::shadow::changes::CasterChanges;
pub use crate::features::shadow::{
    LampsReached, SceneShadowSurface, SecondaryShadowCascade, bounds::ShadowBounds,
};
pub use crate::features::surface::{AmbientReceiverSurface, SceneSurface};
pub use crate::features::view_state::{FeatureView, FeatureViews, RenderFeature};
pub use crate::synthetic::{HitRadianceProducts, RayNormals, RayShape};
pub use casters::CasterTargets;
pub use list::{FeaturePlace, FeatureTable, TableViews};

// Import compatibility for the separately versioned V1 game. There is only one table and
// one erased protocol. New platform code uses their declared names.
pub use crate::features::effect::state::{EffectState, EffectStep, EffectTime, HistoryBinding};
pub use crate::features::shadow::{
    layers::{SunLayer, SunLayers},
    sun::{SunCasterVolume, SunLayerKey},
};
pub use crate::features::views::{
    SecondarySceneSurface, SecondaryView, SecondaryViewError, SecondaryViewFrame,
    SecondaryViewRecord, SecondaryViewRequest, SecondaryViewSlot, ViewAir, ViewClipPlane,
};
pub use crate::resources::quality::{
    QualityError, QualityInvalidation, QualityKnob, QualitySettings,
};

/// The scene forward shader's material hook point: the fragment's one read of its material
/// record, inside `read_surface_material` before the shared shading step samples any texture.
/// A wrapper `fn(MaterialRecord, VertexOutput) -> MaterialRecord` may replace it. The renderer
/// keeps these names stable for it: `MaterialRecord.base`, `.emissive_cutoff` and `.surface`
/// (`vec4<f32>`; roughness in `surface.y`, metalness in `surface.z`) and `VertexOutput.uv`,
/// `.world_position` and `.normal`. Every composed forward variant holds it exactly once.
const MATERIAL_READ: &str = "fetch_material(input)";
/// Default reader for a prepared forward program.
pub const TABLE_MATERIAL_WGSL: &str = crate::shaders::wgsl!(@file "synthetic/forward/table.wgsl");
const MATERIAL_HOOK_NAME: &str = "scene material read";

/// Why [`material_hook_point`] found no single hook point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HookPointError {
    /// The source has no material hook point.
    Missing,
    /// The source has this many material hook points.
    Duplicate(usize),
}

impl std::fmt::Display for HookPointError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Missing => write!(
                f,
                "the scene shader has no `{MATERIAL_HOOK_NAME}` hook point"
            ),
            Self::Duplicate(count) => write!(
                f,
                "the scene shader has {count} `{MATERIAL_HOOK_NAME}` hook points where exactly one is required"
            ),
        }
    }
}

impl std::error::Error for HookPointError {}

/// WGSL of contributed foliage's tier dissolve, `plant_dissolved(pixel, cover)`, true outside the
/// half-open coverage interval `cover = [lo, hi)` of a steady screen-pixel noise. The scene's
/// forward and secondary shaders include it and apply it in `shade` to a fragment's
/// `plant_cover` when a pipeline sets the `scene_plant_dissolve` override. A pass that does not
/// compose the scene, such as a Sun-depth pass, prepends it.
pub const PLANT_DISSOLVE_WGSL: &str = crate::shaders::wgsl!(@file "synthetic/plant_dissolve.wgsl");

/// The byte range of the material hook point in `source`, normally
/// [`SceneSurface::shader_source`]: the fixed call a contributed reader implements.
///
/// # Errors
///
/// [`HookPointError`] when the source has no hook point or more than one.
pub fn material_hook_point(source: &str) -> Result<std::ops::Range<usize>, HookPointError> {
    let mut found = source.match_indices(MATERIAL_READ).map(|(at, _)| at);
    match (found.next(), found.count()) {
        (None, _) => Err(HookPointError::Missing),
        (Some(at), 0) => Ok(at..at + MATERIAL_READ.len()),
        (Some(_), more) => Err(HookPointError::Duplicate(more + 1)),
    }
}
