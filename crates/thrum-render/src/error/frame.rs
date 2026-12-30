//! Frame outcomes shared by the host, scene providers and effects.
//! Whether to retry a surface or publish an error belongs to the host.
use super::{RenderError, timing::TimingError, view::SecondaryViewError};
use crate::{capabilities::culling::CullMode, render_config::Reconstruction};
use std::time::Duration;

/// A frame operation failed; authoritative ticks already committed remain valid.
#[derive(Debug)]
pub enum FrameError {
    /// Diagnostic from the world port during clock, publication or resident world work.
    World(String),
    /// Diagnostic from a scene or contribution callback.
    Scene(String),
    /// GPU preparation, recording, polling or readback failure.
    Gpu {
        /// Frame operation that failed.
        operation: &'static str,
        /// Underlying failure.
        error: crate::error::FrameGpuError,
    },
    /// Device generation was retired by its owner.
    DeviceLost(String),
    /// An external contribution reported an unavailable device capability.
    ContributionDeviceLimit(String),
    /// The effect graph declaration could not be scheduled.
    EffectGraph(crate::error::EffectGraphError),
    /// A secondary view declaration is invalid.
    SecondaryView(SecondaryViewError),
    /// 2D scenes do not support 3D camera culling.
    SpriteCulling(CullMode),
    /// 2D scenes do not support a 3D reconstructor.
    SpriteReconstruction(Reconstruction),
    /// 2D scenes do not support camera chain stages.
    SpriteCameraChain(crate::capabilities::CameraStage),
    /// A scene or sprite input was refused by the renderer.
    Render(RenderError),
    /// Timestamp completion failed, and discarding the failed batch also failed.
    TimingDiscard {
        /// Completion failure.
        finish: TimingError,
        /// Cleanup failure.
        discard: TimingError,
    },
    /// Surface encoding failed permanently for this prepared frame.
    SurfaceEncode {
        /// Drive outcome, including the kind of surface fault.
        report: Box<DriveReport>,
        /// Original failure at the renderer boundary.
        error: RenderError,
    },
    /// A dedicated native command buffer failed in this platform generation.
    NativeCommandBuffer {
        /// Platform generation whose queue must no longer be used.
        generation: u64,
    },
    /// The requested operation cannot use the current prepared state.
    InvalidState(&'static str),
}
impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::World(message) => write!(f, "frame world: {message}"),
            Self::Scene(message) => write!(f, "frame scene: {message}"),
            Self::Gpu { operation, error } => write!(f, "frame GPU: {operation}: {error}"),
            Self::DeviceLost(message) | Self::ContributionDeviceLimit(message) => {
                write!(f, "frame GPU: {message}")
            }
            Self::EffectGraph(error) => write!(f, "frame scene: {error}"),
            Self::SecondaryView(error) => write!(f, "frame scene: {error}"),
            Self::SpriteCulling(mode) => write!(
                f,
                "frame scene: 2D scene refuses camera culling mode {mode:?}"
            ),
            Self::SpriteReconstruction(mode) => {
                write!(f, "frame scene: 2D scene refuses reconstructor {mode:?}")
            }
            Self::SpriteCameraChain(stage) => {
                write!(
                    f,
                    "frame scene: 2D scene refuses camera chain stage '{stage}'"
                )
            }
            Self::Render(error) => write!(f, "frame scene: {error}"),
            Self::TimingDiscard { finish, discard } => {
                write!(
                    f,
                    "frame GPU: could not discard timestamps after {finish}: {discard}"
                )
            }
            Self::SurfaceEncode { error, .. } => write!(f, "frame surface encode: {error}"),
            Self::NativeCommandBuffer { generation } => write!(
                f,
                "native command buffer failed in device generation {generation}"
            ),
            Self::InvalidState(message) => f.write_str(message),
        }
    }
}
impl std::error::Error for FrameError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Gpu { error, .. } => Some(error),
            Self::SurfaceEncode { error, .. } | Self::Render(error) => Some(error),
            Self::EffectGraph(error) => Some(error),
            Self::SecondaryView(error) => Some(error),
            Self::TimingDiscard { finish, .. } => Some(finish),
            _ => None,
        }
    }
}

impl FrameError {
    pub(crate) fn contribution_diagnostic(&self) -> String {
        match self {
            Self::Scene(message) | Self::ContributionDeviceLimit(message) => message.clone(),
            Self::Gpu { operation, error } => format!("{operation}: {error}"),
            _ => self.to_string(),
        }
    }

    /// A GPU-facing operation failed with a typed source.
    pub fn gpu(operation: &'static str, error: impl Into<crate::error::FrameGpuError>) -> Self {
        Self::Gpu {
            operation,
            error: error.into(),
        }
    }
}

impl From<RenderError> for FrameError {
    fn from(error: RenderError) -> Self {
        Self::Render(error)
    }
}

/// For a caller whose errors are still strings, such as a game shell or a capture tool,
/// so it can use `?` on frame host calls.
impl From<FrameError> for String {
    fn from(error: FrameError) -> Self {
        error.to_string()
    }
}

/// Why the surface pass could not be encoded for a frame.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SurfaceFault {
    /// The slot has no presentation binding for the current presenter.
    MissingBinding,
    /// The bound target belongs to a different preparation.
    StaleBinding,
    /// The acquired surface size differs from the current presenter size.
    ExtentMismatch,
    /// The surface pass could not reserve its timing queries.
    Timing(TimingError),
    /// The prepared graph has no matching surface recorder or attachments.
    Graph,
    /// Another renderer failure prevented the surface pass.
    Render,
}

impl std::fmt::Display for SurfaceFault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::MissingBinding => f.write_str("Frame slot has no presentation binding"),
            Self::StaleBinding => f.write_str("Surface binding belongs to another preparation"),
            Self::ExtentMismatch => {
                f.write_str("Acquired surface extent differs from the presenter")
            }
            Self::Timing(error) => write!(f, "Surface pass timing: {error}"),
            Self::Graph => {
                f.write_str("Surface graph has no matching pass recorder or attachments")
            }
            Self::Render => f.write_str("Renderer could not encode the surface pass"),
        }
    }
}

impl std::error::Error for SurfaceFault {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Timing(error) => Some(error),
            _ => None,
        }
    }
}

/// One clock callback. A busy presentation ring drops only its optional view;
/// committed simulation updates are never dropped or applied twice.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "each is one thing that a frame did or did not do"
)]
pub struct DriveReport {
    /// Last complete authoritative tick after this callback.
    pub tick: u64,
    /// First refused tick count for the current stopped overload episode.
    /// Repeats until successful resume; this is state, not an increment.
    pub overload: Option<u64>,
    /// World updates committed in this callback.
    pub completed_ticks: u32,
    /// Due updates left queued by the fixed clock.
    pub queued_ticks: u32,
    /// Changed game values copied from the last committed page for future replication.
    pub projected_changes: usize,
    /// Tick projections overwritten before a consumer drained them; baseline reset required.
    pub projection_lost_ticks: u64,
    /// A GPU view was submitted; `tick` remains the latest authoritative tick.
    /// The submitted source tick is reported by the eventual `FrameSample`.
    pub submitted: bool,
    /// An acquired platform surface received this frame in the same submission.
    pub surface_presented: bool,
    /// That surface shows what lay between the last picture and this one, which waits for
    /// [`show_drawn`](crate::runtime::RenderWorld::show_drawn).
    pub made_up: bool,
    /// Surface encode refusal for this drive, if any.
    pub surface_fault: Option<SurfaceFault>,
    /// A fresh optional view was skipped; a stale scene may still be submitted.
    pub dropped_view: bool,
    /// CPU wall time for the entire callback, including nonblocking GPU polling.
    pub wall: Duration,
}
