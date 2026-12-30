//! Immutable display and completion records. A report remains valid after
//! its frame slot is reused and its device generation has been retired.

use crate::{
    capabilities::culling::{CullMode, CullingSelection},
    command_recording::CommandRecording,
    error::frame::SurfaceFault,
    governor::{DisplayRecord, Order, QualityState, SampleMark, TimingSource},
    render_config::scale::RenderScale,
    resources::quality::QualityKnob,
    visibility::CullingCounts,
};
use std::{sync::Arc, time::Duration};

/// Quality committed for one encoded frame.
#[derive(Clone, Debug)]
pub struct GovernorFrame {
    /// Scale, effect tier and last change.
    pub state: QualityState,
    /// Committed values of the controls governed at this tier.
    pub knobs: Arc<[QualityKnob]>,
    /// The order in which parts give way.
    pub order: Order,
    /// Whether every part that may give way has given all it can.
    pub spent: bool,
    /// Most recently admitted measurement source.
    pub source: Option<TimingSource>,
    /// Budget calculated from the platform's display interval.
    pub budget: Duration,
    /// Display interval and thermal record used to encode the frame.
    pub display: DisplayRecord,
    /// Frame lifecycle mark, retained with a delayed sample.
    pub mark: SampleMark,
    /// Age in submitted frames of the primary aerial lookup used by this frame.
    pub aerial_age: Option<u32>,
    /// Cause of a whole chart update scheduled for this encoded frame.
    pub chart_update: Option<&'static str>,
    /// Active chart refresh's spread and zero-based submission within it.
    pub chart_position: Option<(u32, u32)>,
    /// Input change in tolerances on the submission that chose the refresh's spread.
    pub chart_change: Option<f32>,
}

/// Resolved window output policy for one generation.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct FrameOutput {
    /// Window backing grid when this generation was requested.
    pub backing_extent: [u32; 2],
    /// Prepared scale applied to the backing grid.
    pub output_scale: RenderScale,
    /// Drawable and reconstruction grid.
    pub output_extent: [u32; 2],
    /// The launch configuration selected the output scale.
    pub output_scale_forced: bool,
}

impl FrameOutput {
    /// An output grid with one output pixel per backing pixel.
    #[must_use]
    pub fn native(extent: [u32; 2]) -> Self {
        Self {
            backing_extent: extent,
            output_scale: RenderScale::Native,
            output_extent: extent,
            output_scale_forced: false,
        }
    }

    /// Whether the picture is always drawn at the output's own size.
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn always_whole(&self) -> bool {
        crate::governor::always_whole(self.output_scale)
    }
}

/// One completed simulation-to-GPU frame. GPU pass values are absent when the
/// adapter lacks timestamp queries or a timing readback fails. Callback time
/// excludes deferred GPU completion and must not be added to GPU pass times.
#[derive(Clone, Debug)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "completed telemetry records independent clock, presentation and timing outcomes rather than a mutable state machine"
)]
pub struct FrameSample {
    /// Last complete world tick used by the draw.
    pub tick: u64,
    /// GPU submission order; independent of the visual source tick.
    pub submission_order: u64,
    /// Candidate and predecessor serials packed from the submitted transform state.
    pub history_identity: [u64; 2],
    /// Halton phase packed for this submission, if the view was jittered.
    pub jitter_phase: Option<u32>,
    /// Pixel extent of the drawn scene subrectangle.
    pub render_extent: [u32; 2],
    /// Resolved output policy recorded with this frame.
    pub output: FrameOutput,
    /// Dynamic quality committed for this frame, if enabled.
    pub governor: Option<GovernorFrame>,
    /// Committed updates served in this host call, including catch-up work.
    pub completed_ticks: u32,
    /// Due updates still queued after this call.
    pub queued_ticks: u32,
    /// CPU time spent inside authoritative simulation callbacks.
    pub tick_cpu: Duration,
    /// CPU time for committed-world visit and render-column extraction.
    pub extract_cpu: Duration,
    /// Committed ticks newer than this view at submission.
    pub visual_age_ticks: u32,
    /// Fraction between the previous and current committed world ticks.
    pub presentation_alpha: f32,
    /// Presentation phase at observation plus lead; may exceed one.
    pub display_phase: f32,
    /// Host-clock timestamp supplied to this drive.
    pub observation: Duration,
    /// Lead consumed by this frame's clock sample.
    pub presentation_lead: Duration,
    /// False for endpoint-only clock states.
    pub clock_interpolating: bool,
    /// Host due time of this frame's tick, present only while interpolating.
    pub tick_due_time: Option<Duration>,
    /// Runner's requested target in the host-clock origin, when supplied.
    pub platform_target: Option<Duration>,
    /// Status measured by the host from the same observation as the lead.
    pub lead_status: Option<crate::frame::TargetLeadStatus>,
    /// CPU time for scene mapping, ABI packing and queue writes.
    pub upload_cpu: Duration,
    /// Nanoseconds within upload for live camera, local lights and cascade refit.
    pub view_update_ns: u32,
    /// CPU time through command encoding, finish, submit and completion registration.
    pub encode_cpu: Duration,
    /// Detailed command recording receipt for an explicit Mac diagnostic run.
    pub command_recording: Option<Box<CommandRecording>>,
    /// CPU wall time for this drive call, including nonblocking GPU polling.
    /// Separate completed-report draining is outside this value.
    pub wall: Duration,
    /// CPU wall attributable to the render owner, without `surface_wait`. Inline
    /// hosts exclude their tick callback; threaded hosts keep the rest of the
    /// render callback's wall.
    pub render_cpu: Duration,
    /// Time within `wall` between encoding the scene and submitting it, which
    /// the owner spends waiting for the display to hand over a drawable.
    pub surface_wait: Duration,
    /// The world's updates ran on a thread of their own, beside the picture.
    pub world_threaded: bool,
    /// Actual GPU durations keyed by executed graph pass name. `None` means
    /// unsupported or unusable counters; optional absent passes have no entry.
    pub gpu_pass_ns: Option<crate::timing::SceneGpuTimings>,
    /// Dedicated Metal segment times, separate from wgpu query clock counters.
    pub native_segment: Option<crate::resources::native::NativeSegment>,
    /// GPU time for the optional surface blit, when it was submitted and timed.
    pub gpu_present_ns: Option<f64>,
    /// GPU time for a scene contribution's compute pass alone (already in forward), when one is
    /// attached and timed.
    pub gpu_contribution_ns: Option<f64>,
    /// This frame also wrote an acquired platform surface.
    pub surface_presented: bool,
    /// Surface encode refusal, if the scene completed without presentation.
    pub surface_fault: Option<SurfaceFault>,
    /// The GPU frame completed but its optional timing batch was unusable.
    pub timing_fault: bool,
    /// Whether this frame requested GPU timestamps when it was encoded.
    pub timing_requested: bool,
    /// The camera culling mode the prepared renderer ran this frame with.
    pub culling_mode: CullMode,
    /// Preparation-time request and capability reason for this frame's generation.
    pub culling_selection: CullingSelection,
    /// Requested and resolved direct-light shadow methods.
    pub shadow_selection: crate::capabilities::ShadowSelection,
    /// Requested and resolved ambient occlusion.
    pub ambient_occlusion: crate::capabilities::AmbientOcclusionSelection,
    /// Instances camera culling drew, read back on completion without
    /// timestamps. `None` for Direct, which lists nothing, and when the
    /// readback failed.
    pub camera_culling: Option<CullingCounts>,
    /// Records whose changed ABI bytes were enqueued for upload.
    pub uploaded_rows: u32,
    /// Sprite pass measurements for a 2D scene.
    pub sprites: Option<crate::sprite::SpriteFrameStats>,
    /// Post-display interface work, when the host was prepared with an interface.
    pub interface: Option<crate::sprite::InterfaceFrameStats>,
    /// Queue payload bytes for this update.
    pub uploaded_bytes: usize,
    /// Accepted movers with valid adjacent-tick previous positions.
    pub moving: u32,
    /// Presentation samples, updates or local-light sources dropped.
    pub dropped_presentation: u32,
    /// Local-light references omitted from this prepared view after a cluster
    /// exceeds its capacity. The fixed fixture prepares them once.
    pub dropped_light_references: usize,
    /// Authored presentation light channels clamped during CPU preparation.
    /// Does not count scene colour clamps after GPU exposure.
    pub clamped_light_channels: u32,
    /// Cooked visual product used by this submitted frame, if selected.
    pub visual_revision: Option<[u8; 32]>,
}

impl FrameSample {
    /// Move GPU timing data into storage owned by this consumer.
    ///
    /// Call this before retaining a long history of frame samples. The host
    /// publishes from a finite pool so short-lived samples need no allocation.
    /// Detaching may allocate on the consumer's thread.
    pub fn detach_gpu_timing(&mut self) {
        if let Some(timing) = &mut self.gpu_pass_ns {
            timing.detach();
        }
    }
}

/// Clock of a frame accepted for GPU submission, available before completion.
#[derive(Clone, Copy, Debug)]
pub struct SubmittedFrameClock {
    /// Complete world tick used by the submitted view.
    pub tick: u64,
    /// Fraction between the previous and current committed ticks.
    pub presentation_alpha: f32,
    /// GPU submission order.
    pub submission_order: u64,
    /// Monotonic display time consumed when evaluating the world clock.
    pub display_time: Duration,
    /// Runner's requested target in the host-clock origin, when supplied.
    pub platform_target: Option<Duration>,
    /// Host observation that admitted the committed endpoint.
    pub observation: Duration,
    /// Host due time of the committed endpoint while interpolating.
    pub tick_due_time: Option<Duration>,
    /// Whether the submission wrote to the platform surface.
    pub surface_presented: bool,
}

/// Resource and camera state of one encoded frame, without GPU readback.
#[derive(Clone, Copy, Debug, Default)]
pub struct FrameExtent {
    /// Depth, scene, motion and output resource dimensions.
    pub attachments: [[u32; 2]; 4],
    /// Unique graph textures per slot, including fixed-size shadow maps.
    pub target_textures: u32,
    /// Unpadded texture bytes per slot, excluding driver padding and buffers.
    pub target_bytes: u64,
    /// Matrix packed for the scene's vertex shader, column major.
    pub view_projection: [[f32; 4]; 4],
    /// Previous unjittered matrix, from the same submitted state used for packing.
    pub previous_view_projection: [[f32; 4]; 4],
    /// Presenter source grid.
    pub source: [u32; 2],
    /// Presenter destination grid.
    pub destination: [u32; 2],
    /// Viewport actually selected by the presentation recorder.
    pub viewport: [u32; 4],
    /// Forward-pass viewport and scissor, which share the same pixel rectangle.
    pub forward_rect: [u32; 4],
    /// The reconstruction provider's actual output texture, if enabled.
    pub reconstruction: Option<[u32; 2]>,
    /// Output grid in the prepared history validity key.
    pub history: Option<[u32; 2]>,
    /// Submission that this encoded token will receive on success.
    pub submission: u64,
    /// Presenter/target transition identity, stable between resizes.
    pub revision: u64,
}
