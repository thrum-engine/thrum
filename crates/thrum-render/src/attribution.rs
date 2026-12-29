//! What a pass declares about the work it represents, independent of how it is timed.
use std::sync::Arc;

/// The timing bucket a pass declares. Every graph pass names one, and the frame
/// timing feed sums each bucket by it, never by a pass's name, so a renamed pass
/// keeps its bucket and a new pass cannot be left out of every bucket.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum TimingCategory {
    /// Near Sun shadow map and its caster-list build.
    ShadowNear,
    /// Far Sun shadow map, horizon heights and atmospheric shadow heights.
    ShadowFar,
    /// Local-light cluster build.
    Clusters,
    /// Opaque-phase work: forward, contribution compute, stars and camera culling.
    Forward,
    /// Transform history publication.
    History,
    /// Exposure resolve and the display tone stage.
    Tone,
    /// Atmospheric transmittance preparation.
    AtmosphereTransmittance,
    /// Multiple scattering and ground irradiance preparation.
    AtmosphereMultipleGround,
    /// Sky-view, DFG and reflection preparation.
    AtmosphereSky,
    /// Diffuse irradiance preparation.
    AtmosphereDiffuse,
    /// Aerial perspective preparation.
    AtmosphereAerial,
    /// Temporal inputs and temporal upscaling.
    Temporal,
    /// Contributed effect passes, before and after opaque.
    Effects,
    /// Every pass of a secondary scene view.
    SecondaryViews,
    /// The 2D sprite scene's draws and compute.
    Sprites,
    /// The surface consumer, reported apart from the scene sum.
    Surface,
    /// Copies, readbacks, native segments and acceleration builds, which the
    /// graph records without timestamp writes and reports as unmeasured, and
    /// the readback copy's own diagnostic brackets.
    Transfer,
}

impl TimingCategory {
    /// Every category, in profiler order.
    pub const ALL: [Self; 17] = [
        Self::ShadowNear,
        Self::ShadowFar,
        Self::Clusters,
        Self::Forward,
        Self::History,
        Self::Tone,
        Self::AtmosphereTransmittance,
        Self::AtmosphereMultipleGround,
        Self::AtmosphereSky,
        Self::AtmosphereDiffuse,
        Self::AtmosphereAerial,
        Self::Temporal,
        Self::Effects,
        Self::SecondaryViews,
        Self::Sprites,
        Self::Surface,
        Self::Transfer,
    ];

    /// Whether this bucket is an atmosphere preparation stage.
    #[must_use]
    pub const fn is_atmosphere(self) -> bool {
        matches!(
            self,
            Self::AtmosphereTransmittance
                | Self::AtmosphereMultipleGround
                | Self::AtmosphereSky
                | Self::AtmosphereDiffuse
                | Self::AtmosphereAerial
        )
    }
}

/// The renderer's own frame work: culling, shadows, lighting, temporal and tone stages, the
/// renderer's own scene draws and presentation.
pub const RENDERER_SYSTEM: &str = "renderer";
/// The atmosphere, its charts, the stars and the air's Sun shadow.
pub const SKY_SYSTEM: &str = "sky";
/// The 2D scene's sprite draw and its lights.
pub const SPRITES_SYSTEM: &str = "sprites";
/// The interface stage drawn over the scene.
pub const INTERFACE_SYSTEM: &str = "interface";

/// Most systems one pass names. A declaration naming more keeps the first and marks the set
/// as having an unknown participant, so no participant is silently dropped.
pub const MAX_PASS_OWNERS: usize = 8;

/// The systems that recorded one pass's work.
///
/// Cloning shares the declaration's storage, so a static graph's timing slots take their owners
/// without allocating.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct PassOwners {
    /// Distinct system names in ascending order.
    systems: Arc<[Arc<str>]>,
    /// A participant whose system is not named.
    unknown: bool,
}

impl Default for PassOwners {
    fn default() -> Self {
        Self::unknown()
    }
}

impl PassOwners {
    /// A pass whose declaration names no system.
    #[must_use]
    pub fn unknown() -> Self {
        Self {
            systems: Arc::from([]),
            unknown: true,
        }
    }

    /// No participating systems: a contributor that records no work in this pass.
    ///
    /// Acts as the identity element for [`Self::union`], so a non-participating contributor
    /// neither adds a false system nor poisons a fused pass with an unknown owner.
    #[must_use]
    pub fn none() -> Self {
        Self {
            systems: Arc::from([]),
            unknown: false,
        }
    }

    /// The pass recorded only the named systems' work. An empty list is [`Self::none`].
    #[must_use]
    pub fn of<S: AsRef<str>>(systems: impl IntoIterator<Item = S>) -> Self {
        Self::from_parts(systems, false)
    }

    /// One system's pass.
    #[must_use]
    pub fn system(name: &str) -> Self {
        Self::of([name])
    }

    fn from_parts<S: AsRef<str>>(systems: impl IntoIterator<Item = S>, unknown: bool) -> Self {
        let mut names: Vec<Arc<str>> = systems
            .into_iter()
            .map(|name| Arc::from(name.as_ref()))
            .filter(|name: &Arc<str>| !name.is_empty())
            .collect();
        names.sort();
        names.dedup();
        let overflow = names.len() > MAX_PASS_OWNERS;
        names.truncate(MAX_PASS_OWNERS);
        let unknown = unknown || overflow;
        Self {
            systems: Arc::from(names),
            unknown,
        }
    }

    /// The participants of both sets: a fused pass records each one's work.
    /// [`Self::none`] is the identity element.
    #[must_use]
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return other.clone();
        }
        if other.is_empty() {
            return self.clone();
        }
        if self.unknown == other.unknown && self.systems == other.systems {
            return self.clone();
        }
        // An unknown participant on either side of a fusion stays unknown.
        Self::from_parts(
            self.systems
                .iter()
                .chain(other.systems.iter())
                .map(AsRef::<str>::as_ref),
            self.unknown || other.unknown,
        )
    }

    /// Named systems, ascending, distinct.
    #[must_use]
    pub fn systems(&self) -> &[Arc<str>] {
        &self.systems
    }

    /// Whether some participant of the pass is not named.
    #[must_use]
    pub fn has_unknown(&self) -> bool {
        self.unknown
    }

    /// Whether this set represents no participation (neither named systems nor unknown).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.systems.is_empty() && !self.unknown
    }

    /// Whether this is the same shared set, compared without reading the names.
    pub(crate) fn same_storage(&self, other: &Self) -> bool {
        self.unknown == other.unknown && Arc::ptr_eq(&self.systems, &other.systems)
    }
}

/// Renderer pass whose draws can be shared with inline sky or a scene contribution.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum FusedPassRole {
    /// Main forward opaque pass (synthetic geometry, optional inline sky, opaque contribution).
    Opaque,
    /// Main Sun shadow cascades and horizon heights (synthetic casters, shadow contribution).
    Shadow,
    /// Ambient receiver raster pass (synthetic geometry, opaque contribution).
    AmbientReceiver,
    /// Secondary view opaque pass (synthetic geometry, secondary-enabled opaque contribution).
    SecondaryOpaque,
    /// Secondary view Sun shadow pass (synthetic casters, secondary-enabled shadow contribution).
    SecondaryShadow,
}

/// Information a timestamp batch needs to identify the work behind one slot.
/// Several concrete passes can share the same attribution, for example the
/// two Sun shadow cascades when they have the same caster set.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub(crate) enum Participation {
    /// A native pass whose owner is known only at recording time.
    Unassigned,
    Renderer,
    Sky,
    Interface,
    Sprites,
    Fused(FusedPassRole),
    /// The opaque contribution draws without built-in geometry or sky.
    OpaqueContribution,
    Upload,
    Compute,
    Effect(u32),
    AfterOpaque(u32),
}

impl Participation {
    /// What a declaration can say before the scene supplies its participants.
    pub(crate) fn declared(self) -> PassOwners {
        match self {
            Self::Renderer | Self::Fused(_) | Self::OpaqueContribution => {
                PassOwners::system(RENDERER_SYSTEM)
            }
            Self::Sky => PassOwners::system(SKY_SYSTEM),
            Self::Sprites => PassOwners::system(SPRITES_SYSTEM),
            Self::Interface => PassOwners::system(INTERFACE_SYSTEM),
            Self::Unassigned
            | Self::Upload
            | Self::Compute
            | Self::Effect(_)
            | Self::AfterOpaque(_) => PassOwners::unknown(),
        }
    }
}
