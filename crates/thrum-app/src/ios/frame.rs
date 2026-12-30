//! One frame sent from the shell to the render owner and the observations sent back.

use std::{fmt::Write as _, time::Duration};

use thrum_render::{
    frame::TargetLeadStatus,
    runtime::{DriveReport, FrameWorld, SceneSource},
};

use crate::{frame::SAMPLE_SLOTS, ios_lease::SurfaceLease};

pub(super) type Lease = SurfaceLease<wgpu::Surface<'static>>;

/// Where a qualification stall holds the lease section.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum StallPoint {
    /// After acquiring, before the epoch checks: revocation drops the drawable.
    AfterAcquire,
    /// After the last epoch check, before `present`: the admitted present
    /// completes after a revocation that lands here.
    BeforePresent,
}

pub(super) type FrameRequest = crate::frame::FrameRequest<FrameAdmission>;

pub(super) struct FrameAdmission {
    /// The shell permits drawable acquisition (its view is shown).
    pub(super) present: bool,
    /// The screen's refresh and the phone's heat.
    pub(super) display: thrum_render::governor::DisplayRecord,
    /// How often the screen has asked for a picture.
    pub(super) display_tick: u64,
    /// Qualification only: hold an acquired drawable inside the lease section.
    pub(super) stall: Option<(StallPoint, Duration)>,
    #[cfg(feature = "interface")]
    pub(super) interface: Option<crate::OutputMetrics>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) enum SurfaceStatus {
    /// Presented under the request's epoch.
    Presented,
    /// The world advanced but no view could use a drawable.
    NoView,
    /// The shell withheld acquisition (hidden view).
    Denied,
    /// No lease, or the epoch changed before acquisition.
    NoLease,
    /// wgpu returned no drawable (timeout or occluded).
    Missing,
    /// The surface needs configuration; pending frames delay it.
    Reconfigure,
    /// A drawable was acquired, but the epoch changed before presentation.
    StaleDropped,
    /// The device is lost: no call was made on it, nothing was presented.
    DeviceLost,
    /// The request named an older device generation; it was refused unrun.
    StaleGeneration,
}

pub(super) type FrameReply<R> = crate::frame::FrameReply<Option<DriveReport>, FrameObservation<R>>;

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent per-frame witnesses, not a state machine"
)]
pub(super) struct FrameObservation<R> {
    /// Lease epoch admitted by the request.
    pub(super) epoch: u64,
    pub(super) frame_extent: Option<thrum_render::runtime::FrameExtent>,
    pub(super) drawable: [u32; 2],
    pub(super) status: SurfaceStatus,
    pub(super) cooked: String,
    pub(super) pending_frames: usize,
    pub(super) headroom: f32,
    pub(super) format: Option<wgpu::TextureFormat>,
    pub(super) acquired: bool,
    /// The acquire call ran without the requested epoch and extent configured.
    pub(super) unconfigured_acquire: bool,
    pub(super) presentable_encode: bool,
    pub(super) configured: bool,
    pub(super) stalled: bool,
    /// Presented, then found revoked: the present was ordered before the
    /// shell's revocation.
    pub(super) raced_present: bool,
    /// Dropped before presenting: the drawable's size was not the extent the
    /// shell last observed.
    pub(super) extent_dropped: bool,
    /// Presented, then the shell's observed extent differed from the drawable.
    pub(super) old_extent_present: bool,
    /// A recorded frame was skipped on a healthy device: the engine flushed
    /// its staged writes with an empty queue submit.
    pub(super) empty_submit: bool,
    /// A recorded frame was abandoned after loss, with no queue call.
    pub(super) abandoned: bool,
    /// Submission order and predecessor of an encoded frame cancelled in the background.
    pub(super) background_discard: Option<(u64, u64)>,
    pub(super) readback: Option<R>,
    pub(super) inline_overloads: (u64, u64),
}

impl<R> FrameObservation<R> {
    pub(super) fn native_witness<W: FrameWorld, V: SceneSource<W::Page>>(
        &mut self,
        host: &thrum_render::runtime::RenderWorld<W, V>,
    ) {
        if let Some(native) = host.native_witness_report() {
            let _ = write!(
                self.cooked,
                "\nnative_selection={:?}\nnative_encoded={}\nnative_submitted={}\nnative_discarded={}\nnative_resets={}\nnative_completed={}\n",
                native.selection,
                native.encoded,
                native.submitted,
                native.discarded,
                native.resets,
                native.completed
            );
        }
    }
}
pub(super) fn frame_reply<R>(
    request: &FrameRequest,
    generation: u64,
    target: TargetLeadStatus,
) -> FrameReply<R> {
    FrameReply {
        sequence: request.sequence,
        device_generation: generation,
        outcome: None,
        samples: [const { None }; SAMPLE_SLOTS],
        target_status: Some(target),
        acquire_wall: None,
        surface_extent: request.extent,
        platform: FrameObservation {
            epoch: request.surface_generation,
            frame_extent: None,
            drawable: [0; 2],
            status: SurfaceStatus::NoView,
            cooked: String::new(),
            pending_frames: 0,
            headroom: 1.0,
            format: None,
            acquired: false,
            unconfigured_acquire: false,
            presentable_encode: false,
            configured: false,
            stalled: false,
            raced_present: false,
            extent_dropped: false,
            old_extent_present: false,
            empty_submit: false,
            abandoned: false,
            background_discard: None,
            readback: None,
            inline_overloads: (0, 0),
        },
    }
}
