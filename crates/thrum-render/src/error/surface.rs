//! Surface preparation and encoding failures.

use super::timing::TimingError;

/// A presentation preparation or encode boundary could not be used.
#[derive(Debug)]
pub enum PresentError {
    /// The surface format is outside the supported profiles.
    UnsupportedFormat,
    /// A zero, oversized or stale surface extent was supplied.
    Extent,
    /// A target or binding belongs to another device generation or presenter.
    StaleTarget,
    /// The closed graph contains no prepared presentation recorder.
    GraphPassMismatch,
    /// Optional timestamp batch lacks this pass or belongs to another generation.
    Timing(TimingError),
    /// The GPU rejected the prepared shader or pipeline.
    Validation(wgpu::Error),
}

impl std::fmt::Display for PresentError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedFormat => {
                f.write_str("Surface format is outside the supported profiles")
            }
            Self::Extent => f.write_str("Surface extent is zero, oversized or stale"),
            Self::StaleTarget => {
                f.write_str("Surface binding belongs to another presenter or device generation")
            }
            Self::GraphPassMismatch => f.write_str("Presentation graph lacks a matching recorder"),
            Self::Timing(error) => write!(f, "Presentation timing: {error}"),
            Self::Validation(error) => write!(f, "GPU refused the presentation pipeline: {error}"),
        }
    }
}

impl std::error::Error for PresentError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Timing(error) => Some(error),
            Self::Validation(error) => Some(error),
            _ => None,
        }
    }
}
