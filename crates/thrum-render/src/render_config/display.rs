//! Per-view choices encoded in a scene request, shared by look selection and display.

use crate::shader_constants::{
    OVERLAY_EXPOSURE_ZONES, OVERLAY_MOTION, OVERLAY_TEMPORAL_INPUTS, OVERLAY_UNDITHERED,
    TONE_MAP_FILMIC, TONE_MAP_NEUTRAL_HIGHLIGHTS, TONE_MAP_STANDARD,
};

/// Reconstruction selection fixed at generation preparation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Reconstruction {
    /// Spatial output with no temporal history consumer.
    #[default]
    Off,
    /// Registry-selected portable temporal resolve.
    Taau,
    /// Apple MetalFX temporal reconstruction with a prepared TAAU twin.
    MetalFx,
    /// Independent 32-offset box reference for held-state qualification.
    Reference,
}

/// Per-view SDR tone/gamut policy, independent of fixed or incident exposure.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u32)]
pub enum SdrToneMap {
    /// Historical luminance Reinhard followed by maximum-channel normalization.
    #[default]
    Reinhard = 0,
    /// Smooth highlight compression/desaturation without a material shadow toe.
    /// This is not a reproduction of the standard Khronos PBR Neutral operator.
    NeutralHighlights = TONE_MAP_NEUTRAL_HIGHLIGHTS,
    /// Luminance contrast around metered grey, a long shoulder and
    /// constant-luminance gamut compression for high dynamic range scenes.
    Filmic = TONE_MAP_FILMIC,
    /// The response of a new scene: middle grey near sRGB 118 and a sunlit white near 235, with
    /// contrast between them and a shoulder that takes the display's headroom. An SDR capture
    /// and an extended-range panel show one picture up to a stop and a half above grey.
    Standard = TONE_MAP_STANDARD,
}

/// Per-view diagnostic drawn by the display pass in place of the tone-mapped scene.
/// It reads exposed scene luminance before the tone scale, so it is identical for every
/// [`SdrToneMap`], and it writes exact palette codes without dither.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
#[repr(u32)]
pub enum DisplayOverlay {
    /// The tone-mapped scene. Its pixels are byte-identical to a view with no overlay.
    #[default]
    Off = 0,
    /// Exposed luminance in one-stop false-colour bands, from -6 to +6 stops relative to
    /// an 18% grey Lambertian card lit at the metered illuminance with zero compensation.
    ExposureZones = OVERLAY_EXPOSURE_ZONES,
    /// Motion in render pixels: red is right, green is down, blue is magnitude.
    /// Magenta marks invalid correspondence; olive is stationary.
    Motion = OVERLAY_MOTION,
    /// Actual reactive/depth/motion inputs. Requires temporal inputs at preparation.
    TemporalInputs = OVERLAY_TEMPORAL_INPUTS,
    /// Opaque geometry as seen by camera rays. Select at preparation on a
    /// ray-capable scene to prepare the traced view.
    TracedGeometry = 4,
    /// Ordinary mapped colour without the final 8-bit dither, for exact display comparisons.
    Undithered = OVERLAY_UNDITHERED,
    /// Primary camera rays shaded by radiance at a hit, tone-mapped with the scene.
    TracedReflection = 6,
}

/// One stage of the camera chain, named when a scene prepares it or a value is refused.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash, Ord, PartialOrd)]
pub enum CameraStage {
    /// HDR lens bloom after reconstruction.
    Bloom,
    /// Exposure that follows how bright the picture is.
    Eye,
}

impl CameraStage {
    /// Stable stage name used in refusal errors and diagnostics.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Bloom => "bloom",
            Self::Eye => "eye",
        }
    }
}

impl std::fmt::Display for CameraStage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

/// Deliberate control arms for MetalFX target qualification.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MetalFxProbe {
    /// Encode the production inputs and reset decision.
    #[default]
    None,
    /// Reverse both motion axes without altering the scene.
    #[cfg(feature = "creation-counters")]
    ReverseMotion,
    /// Reverse only the horizontal sampling offset.
    #[cfg(feature = "creation-counters")]
    ReverseJitterX,
    /// Reverse only the vertical sampling offset.
    #[cfg(feature = "creation-counters")]
    ReverseJitterY,
    /// Suppress resets after the first native encode.
    #[cfg(feature = "creation-counters")]
    SkipReset,
    /// Suppress the reset on the first native encode of a new scaler.
    #[cfg(feature = "creation-counters")]
    SkipFirstReset,
}
