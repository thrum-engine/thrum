//! Independent controls for the trace, its stops and its light sources.
pub(crate) const MAX_TRACE_SAMPLES: u32 = 768;

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct Quality {
    pub stride: u32,
    pub light_samples: u32,
    pub layer_percent: u32,
    pub step: f32,
    pub cap: u32,
    /// Samples after which a ray's step has doubled. Zero keeps it.
    pub lengthen: u32,
    /// Sunlight that lit clouds return, as a percentage of the proving game's.
    pub sunlight: u32,
}

/// Resolution and march controls, independent of the authoritative weather.
#[derive(Clone, Copy, Debug)]
pub struct SkyProfile {
    /// Render extent; the layer never scales to the display extent.
    pub extent: [u32; 2],
    /// Metres between near samples, increasing with ray footprint.
    pub step: f32,
    /// Number of local full-density Sun samples, from zero to three.
    pub light_samples: u32,
    /// Trace one texel per square block; 1, 2 or 4. Resets and frames where
    /// the sparse samples cannot carry the contour trace every texel. It holds
    /// with ground condensate too, where land that comes into sight is traced at once.
    /// One sparse refresh cycle is this stride squared, in submitted frames.
    pub refresh_stride: u32,
}

/// Where a trace texel's rays end, and whether a refresh can leave texels out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Stops {
    /// One stop for the texel, at the depth of its centre.
    Centre,
    /// One stop for each of the texel's four pixels. Off its turn a texel keeps the last ones.
    SparseSky,
    /// [`Self::SparseSky`] with ground condensate in front of the land.
    SparseGround,
}

impl Stops {
    /// Whether each pixel of a texel has its own stop, which it keeps between refreshes.
    pub(super) fn per_pixel(self) -> bool {
        self != Self::Centre
    }

    /// Whether the rays pass through ground condensate.
    pub(super) fn ground(self) -> bool {
        self == Self::SparseGround
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BillowDetail {
    Disabled,
    Enabled,
}

impl BillowDetail {
    pub(super) fn flag_offset(self) -> f32 {
        match self {
            Self::Enabled => 0.0,
            Self::Disabled => 8.0,
        }
    }
}

/// Which light a deck is drawn with.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum DeckLight {
    /// The view's own, tuned by eye.
    #[default]
    Own,
    /// The one that the sky overlay integrates for all that the deck lights.
    Shared,
}

impl DeckLight {
    /// The line that tells a shader which light it has.
    pub(super) fn constant(self) -> String {
        format!("const SHARED_LIGHT: bool = {};", self == Self::Shared)
    }
}
