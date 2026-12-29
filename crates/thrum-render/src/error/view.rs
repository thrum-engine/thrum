//! Failures reported while admitting a secondary view.

/// Why a secondary-view declaration or request was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SecondaryViewError {
    /// The profile permits at most four slots for the whole scene.
    SlotLimit,
    /// The device cannot bind the reconstruction record alongside view inputs.
    RecordLimit,
    /// The per-view local-light table cannot be prepared within the device profile.
    LightingLimit,
    /// The view's extra stage bindings exceed the device's shader profile.
    ShaderLimit,
    /// A scale, viewport or device texture extent is invalid.
    InvalidExtent,
    /// A request must use a checked rigid perspective camera.
    InvalidCamera,
    /// The declared horizontal coordinates must exactly match the frame's main camera.
    CameraOffVertical,
    /// The clip plane is nonfinite or degenerate.
    InvalidClipPlane,
    /// Air from a plane requires a level clip plane.
    AirNeedsLevelPlane,
    /// Least size must be finite and nonnegative.
    InvalidLeastSize,
    /// Cascade count or reach is outside the supported profile.
    InvalidShadowProfile,
}

impl std::fmt::Display for SecondaryViewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::SlotLimit => "secondary view slot limit (four) exceeded",
            Self::RecordLimit => "secondary view record exceeds device binding limits",
            Self::LightingLimit => "secondary view local-light table exceeds its profile",
            Self::ShaderLimit => "secondary view shader inputs exceed device stage limits",
            Self::InvalidExtent => "invalid secondary view extent",
            Self::InvalidCamera => "secondary view camera must be rigid and perspective",
            Self::CameraOffVertical => "secondary view camera is off the main camera's vertical",
            Self::InvalidClipPlane => "invalid secondary view clip plane",
            Self::AirNeedsLevelPlane => "secondary view air from plane requires a level clip plane",
            Self::InvalidLeastSize => "invalid secondary view least size",
            Self::InvalidShadowProfile => "invalid secondary view shadow profile",
        })
    }
}

impl std::error::Error for SecondaryViewError {}
