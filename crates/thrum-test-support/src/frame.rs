//! Shared input for a profiler and its live scene fixture.
pub mod fixture;

use std::time::Duration;
use thrum_render::{capabilities::AmbientOcclusionSelection, runtime::FrameSample};

/// A completed frame with no GPU timing, for tests across the crate.
#[must_use]
pub fn sample(order: u64) -> FrameSample {
    use thrum_render::synthetic::{CullMode, CullingReason, CullingSelection};
    FrameSample {
        output: thrum_render::runtime::FrameOutput::native([64, 64]),
        native_segment: None,
        command_recording: None,
        display_phase: 1.0,
        observation: Duration::ZERO,
        presentation_lead: Duration::ZERO,
        clock_interpolating: false,
        tick_due_time: None,
        platform_target: None,
        lead_status: None,
        tick: order,
        submission_order: order,
        history_identity: [0; 2],
        jitter_phase: None,
        render_extent: [64; 2],
        governor: None,
        completed_ticks: 1,
        queued_ticks: 0,
        tick_cpu: Duration::from_micros(order),
        extract_cpu: Duration::ZERO,
        visual_age_ticks: 0,
        presentation_alpha: 1.0,
        upload_cpu: Duration::ZERO,
        view_update_ns: 0,
        encode_cpu: Duration::ZERO,
        wall: Duration::ZERO,
        render_cpu: Duration::ZERO,
        surface_wait: Duration::ZERO,
        world_threaded: false,
        gpu_pass_ns: None,
        gpu_present_ns: None,
        gpu_contribution_ns: None,
        surface_presented: true,
        surface_fault: None,
        timing_fault: false,
        timing_requested: true,
        culling_mode: CullMode::Direct,
        shadow_selection: thrum_render::synthetic::ShadowSelection::default(),
        ambient_occlusion: AmbientOcclusionSelection::default(),
        culling_selection: CullingSelection {
            requested: CullMode::Direct,
            resolved: CullMode::Direct,
            reason: CullingReason::RequestedDirect,
        },
        camera_culling: None,
        sprites: None,
        interface: None,
        uploaded_rows: 0,
        uploaded_bytes: 0,
        moving: 0,
        dropped_presentation: 0,
        dropped_light_references: 0,
        clamped_light_channels: 0,
        visual_revision: None,
    }
}
