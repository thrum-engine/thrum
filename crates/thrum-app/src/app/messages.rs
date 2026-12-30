//! Window wakeups, jobs sent to the render owner and the replies read by the window and its observers.

use std::time::Duration;

use thrum_render::runtime::{
    DriveReport, ExtentRequest, FrameError, FrameSample, FrameWorld, RenderWorld, SceneSource,
};

use super::output_scale::OutputRequest;
use crate::frame::SAMPLE_SLOTS;

#[derive(Clone, Copy, Debug)]
pub(super) enum UserEvent {
    WorldAdvanced,
    DisplayTarget {
        target: f64,
        callback: f64,
        number: u64,
    },
    DisplayParametersChanged,
    ThermalState(thrum_render::governor::ThermalState),
    RenderDone,
    DeviceLost(u64),
    ControlsEdited,
    ExtentResize([u32; 2]),
    ExtentCaptured,
    /// A watched parameter or game file settled on new bytes; [`crate::file_watch::FileWatch::take`] says which.
    FilesSaved,
}

pub(super) type FrameRequest<E> = crate::frame::FrameRequest<FrameEdits<E>>;
pub(super) struct FrameEdits<E> {
    pub(super) dispatched_at: Option<f64>,
    pub(super) profile_revision: u64,
    pub(super) timing_requested: bool,
    /// Whether to make up a picture between each two.
    pub(super) make_up: bool,
    pub(super) picture: Option<u64>,
    pub(super) extent: ExtentRequest,
    pub(super) edits_revision: u64,
    pub(super) mode_held: bool,
    pub(super) fixed_period: Option<f64>,
    pub(super) governor_display: thrum_render::governor::DisplayRecord,
    pub(super) display_tick: u64,
    pub(super) edits: E,
}
pub(super) enum RenderJob<E> {
    Frame(FrameRequest<E>),
    #[cfg(feature = "interface")]
    LoseForInterfaceProof,
    Recover {
        from_generation: u64,
        generation: u64,
        output: OutputRequest,
        backing_scale: u64,
        surface_generation: u64,
    },
    Finish,
}
#[derive(Clone, Copy, Default)]
pub(super) struct FrameCounters {
    pub(super) skipped_views: u64,
    pub(super) expired_views: u64,
    pub(super) missed_surfaces: u64,
    pub(super) lost_reports: u64,
    pub(super) inline_overloads: (u64, u64),
}
impl FrameCounters {
    pub(super) fn read<W: FrameWorld, V: SceneSource<W::Page>>(host: &RenderWorld<W, V>) -> Self {
        Self {
            skipped_views: host.dropped_views(),
            expired_views: host.dropped_stale_views(),
            missed_surfaces: host.dropped_surface(),
            lost_reports: host.dropped_reports(),
            inline_overloads: (0, 0),
        }
    }
}
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) enum SurfaceStatus {
    #[default]
    NotAttempted,
    Presented,
    DisplayTargetExpired,
    DisplayIntervalServed,
    FrameSlotsOccupied,
    TimingReportsFull,
    WorldOverloaded,
    WorldPageUnavailable,
    SceneFrameUnavailable,
    DrawableTimeout,
    WindowExtentEmpty,
    SurfaceConfigurationPending,
    SurfaceConfigurationBlocked,
    SurfacePreparationBusy,
    SubmissionSkipped,
    Occluded,
    NeedsReconfigure,
    SurfaceEpochChanged,
    ConfigurationRefused(String),
}
pub(super) struct RecoveryInfo {
    pub(super) format: wgpu::TextureFormat,
    pub(super) adapter_name: String,
}
pub(super) enum RecoveryFailure {
    Unavailable(String),
    Fatal(String),
}
impl RecoveryFailure {
    pub(super) fn frame(error: FrameError) -> Self {
        match error {
            FrameError::Gpu { operation, error } => {
                Self::Unavailable(format!("{operation}: {error}"))
            }
            FrameError::DeviceLost(message) | FrameError::ContributionDeviceLimit(message) => {
                Self::Unavailable(message)
            }
            error @ FrameError::TimingDiscard { .. } => Self::Unavailable(error.to_string()),
            other => Self::Fatal(other.to_string()),
        }
    }
}
pub(super) enum RenderOutcome {
    Frame(Result<DriveReport, String>),
    DeviceLost,
    Recovered {
        attempted: u64,
        result: Result<RecoveryInfo, RecoveryFailure>,
    },
    Finish(Result<Finished, String>),
}
pub(super) struct Finished {
    pub(super) samples: Vec<FrameSample>,
    pub(super) lost_device: bool,
}
pub(super) type RenderReply<R> = crate::frame::FrameReply<RenderOutcome, FrameReadback<R>>;

pub(super) struct FrameReadback<R> {
    pub(super) profile_revision: u64,
    pub(super) profile_minimum: u64,
    pub(super) picture: Option<crate::next_picture::Reply>,
    pub(super) counters: FrameCounters,
    pub(super) worker_wall: Duration,
    pub(super) retire_target: bool,
    pub(super) surface_status: SurfaceStatus,
    pub(super) transition_error: Option<String>,
    pub(super) surface_format: wgpu::TextureFormat,
    pub(super) readback: R,
    pub(super) presented: Option<crate::DisplayRecord>,
}

pub(super) fn new_reply<R>(
    sequence: u64,
    generation: u64,
    extent: [u32; 2],
    format: wgpu::TextureFormat,
    readback: R,
) -> RenderReply<R> {
    RenderReply {
        sequence,
        device_generation: generation,
        outcome: RenderOutcome::DeviceLost,
        samples: [const { None }; SAMPLE_SLOTS],
        target_status: None,
        acquire_wall: None,
        surface_extent: extent,
        platform: FrameReadback {
            profile_revision: 0,
            profile_minimum: 0,
            counters: FrameCounters::default(),
            worker_wall: Duration::ZERO,
            retire_target: false,
            surface_status: SurfaceStatus::NotAttempted,
            transition_error: None,
            surface_format: format,
            readback,
            presented: None,
            picture: None,
        },
    }
}
