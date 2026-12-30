//! A surface build can run concurrently with presentation. A cancellation discards
//! the detached candidate, including its capture target and resized contribution.

use crate::{
    device::creation::{CreationPhase, Ledger},
    error::frame::FrameError,
    resources::{
        presentation::{PresenterInputs, SurfacePresenter},
        readback::CaptureSource,
    },
    runtime::{
        sample::FrameOutput,
        slot::FrameSlot,
        submitted_capture::{Tap, TapOwner, TapSpec, capture_extent},
    },
    runtime_host::targets,
};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

/// Detached preparation for a new render and output extent. The inputs
/// retain handles to the current device's pipelines and extent-independent
/// resources, and own no world, queue submission state or surface.
pub struct ExtentPrepareInputs {
    pub(super) extent: [u32; 2],
    pub(super) output: Option<FrameOutput>,
    pub(super) format: wgpu::TextureFormat,
    pub(super) device: wgpu::Device,
    pub(super) queue: wgpu::Queue,
    pub(super) creations: Ledger,
    pub(super) targets: targets::TargetPreparation,
    pub(super) presenter: PresenterInputs,
    pub(super) owner: Arc<()>,
    pub(super) generation: u64,
    pub(super) source: CaptureSource,
    pub(super) capture: Option<TapSpec>,
    pub(super) capture_owner: Option<Arc<TapOwner>>,
    pub(super) contribution: Option<targets::ContributionResize>,
}

/// A fully bound generation that can be taken after the surface configures.
pub struct PreparedExtent {
    pub(super) capture: Option<Tap>,
    pub(super) capture_owner: Option<Arc<TapOwner>>,
    pub(super) contribution: Option<targets::ContributionExtent>,
    pub(super) extent: [u32; 2],
    pub(super) output: Option<FrameOutput>,
    pub(super) slots: Vec<FrameSlot>,
    pub(super) presenter: SurfacePresenter,
    pub(super) owner: Arc<()>,
    pub(super) generation: u64,
}

impl ExtentPrepareInputs {
    /// Build entirely on the preparation thread. Cancellation discards the
    /// detached resources there while the host may keep presenting.
    /// # Errors
    /// Returns a preparation, allocation or validation fault for this request.
    pub fn build(mut self, cancel: &AtomicBool) -> Result<Option<PreparedExtent>, FrameError> {
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        let _region = self
            .creations
            .region(CreationPhase::GenerationBuild, "prepare scene extent");
        let allocation = self.device.push_error_scope(wgpu::ErrorFilter::OutOfMemory);
        let validation = self.device.push_error_scope(wgpu::ErrorFilter::Validation);
        let result = (|| {
            let contribution = self
                .contribution
                .map(|resize| self.targets.resize_contribution(resize))
                .transpose()?;
            let presenter = self
                .presenter
                .prepare_format(self.extent, self.extent, self.format)
                .map_err(|error| FrameError::gpu("scene presenter extent", error))?
                .with_whole(self.output.is_some_and(|output| output.always_whole()));
            self.targets = self.targets.shown_on((&presenter).into());
            let mut slots = self.targets.prepare_slots(
                &self.queue,
                self.extent,
                self.source,
                Some(cancel),
                None,
            )?;
            if cancel.load(Ordering::Acquire) {
                return Ok(None);
            }
            self.targets.bind_presenter(&mut slots, &presenter)?;
            let capture = self
                .capture
                .map(|spec| {
                    let source = spec.source_for_format(Some(self.format));
                    let extent = capture_extent(source, &slots[0].target, Some(&presenter), None);
                    Tap::prepare_extent(spec, self.format, self.generation, extent)
                })
                .transpose()?;
            Ok(Some(PreparedExtent {
                capture,
                capture_owner: self.capture_owner,
                contribution,
                extent: self.extent,
                output: self.output,
                slots,
                presenter,
                owner: self.owner,
                generation: self.generation,
            }))
        })();
        let validation_error = pollster::block_on(validation.pop());
        let allocation_error = pollster::block_on(allocation.pop());
        if cancel.load(Ordering::Acquire) {
            return Ok(None);
        }
        if let Some(error) = validation_error.or(allocation_error) {
            return Err(FrameError::gpu("extent preparation", error));
        }
        result
    }
}
