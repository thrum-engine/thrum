//! Detached graph inputs and output bindings. A build may finish after the active
//! surface changes. The scheduler decides whether to take the completed ring.

use super::{
    renderer::{FrameTarget, PreparedRenderer},
    slot::FrameSlot,
};
use crate::{
    capabilities::DeviceContext,
    error::frame::FrameError,
    features::frame_timing::SceneTimingLayout,
    graph::IN_FLIGHT,
    resources::{
        presentation::{SurfacePresenter, SurfaceProfile},
        readback::{CaptureLimits, CaptureSource},
    },
    solid::Solid,
    sprite::{PreparedSprites, SpriteTarget},
    synthetic::{
        ForwardObservationRequest, ForwardObservationSelection, OffscreenTarget,
        SyntheticTargetInputs, select_forward_observation_for_capabilities,
    },
    timing::GpuTimings,
};
#[cfg(not(target_arch = "wasm32"))]
use crate::{
    contribution::{ExtentResizeJob, FeatureEntry, SecondaryResize, SecondaryViewSlot},
    synthetic::{PreparedSynthetic, secondary::SecondarySet},
};
use std::sync::atomic::{AtomicBool, Ordering};

enum TargetInputs {
    ThreeD(Solid<SyntheticTargetInputs>),
    TwoD(Box<PreparedSprites>),
}

/// What a ring of slots is shown on.
#[derive(Clone, Copy, Default)]
pub(crate) struct Destination {
    /// Slots time a pass to a surface.
    surface: bool,
    /// That surface, where it is known.
    profile: Option<SurfaceProfile>,
    /// Pictures are always drawn at the size they are shown.
    whole: bool,
}

impl Destination {
    pub(super) fn sprite(profile: Option<SurfaceProfile>) -> Self {
        Self {
            surface: profile.is_some(),
            profile,
            whole: false,
        }
    }

    /// Each sprite graph describes its own attachments. The presenter samples
    /// the assembled window in a single pass after the last pane is ready.
    pub(crate) fn pane(mut self, extent: [u32; 2]) -> Self {
        if let Some(profile) = &mut self.profile {
            profile.extent = extent;
        }
        self
    }

    /// A surface that is not known yet, or none.
    pub(crate) fn surface(surface: bool) -> Self {
        Self {
            surface,
            ..Self::default()
        }
    }
}

impl From<&SurfacePresenter> for Destination {
    fn from(presenter: &SurfacePresenter) -> Self {
        Self {
            surface: true,
            profile: Some(presenter.profile()),
            whole: presenter.always_whole(),
        }
    }
}

impl From<Option<&SurfacePresenter>> for Destination {
    fn from(presenter: Option<&SurfacePresenter>) -> Self {
        presenter.map_or_else(Self::default, Self::from)
    }
}

pub(crate) struct TargetPreparation {
    inputs: TargetInputs,
    capabilities: DeviceContext,
    timing: Option<SceneTimingLayout>,
    // Timed passes of a 2D slot. A 3D slot counts its target's compiled graphs.
    sprite_passes: u32,
    /// Prepare 3D slots that can copy their depth to a capture.
    copy_depth: bool,
    destination: Destination,
}

/// A capacity change may include a new set of private cameras. A secondary-only
/// resize keeps the existing contribution admission rules.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ContributionResize {
    extents: Option<Vec<[u32; 2]>>,
    job: ExtentResizeJob,
}

#[cfg(not(target_arch = "wasm32"))]
impl ContributionResize {
    pub(crate) fn for_scene(
        prepared: &PreparedRenderer,
        contribution: Option<&dyn FeatureEntry>,
        extent: [u32; 2],
    ) -> Result<Option<Self>, FrameError> {
        if let (Some(scene), Some(contribution)) = (prepared.three_d(), contribution) {
            let slots = contribution.secondary_view_slots();
            SecondaryViewSlot::validate(&slots, extent, prepared.capabilities().limits())
                .map_err(FrameError::SecondaryView)?;
            let extents: Vec<_> = slots.iter().map(|slot| slot.extent(extent)).collect();
            let resize_secondary = extents.iter().copied().ne(scene.secondary_extents());
            if contribution.needs_render_capacity(extent) {
                let job = contribution
                    .extent_resize_job(extent, resize_secondary)?
                    .ok_or(FrameError::InvalidState(
                        "missing contribution extent resize job",
                    ))?;
                return Ok(Some(Self {
                    extents: resize_secondary.then_some(extents),
                    job,
                }));
            } else if resize_secondary {
                // A secondary-only resize keeps the original admission rules,
                // including a list whose members have no private replacements.
                let secondary =
                    contribution
                        .secondary_resize_job()?
                        .ok_or(FrameError::InvalidState(
                            "missing secondary view resize job",
                        ))?;
                let job: ExtentResizeJob = Box::new(move |views| {
                    secondary(
                        views.ok_or(FrameError::InvalidState("missing resized secondary views"))?,
                    )
                });
                return Ok(Some(Self {
                    extents: Some(extents),
                    job,
                }));
            }
        }
        Ok(None)
    }
}

/// The graph and views form one replacement. No active view changes until
/// the scheduler accepts the new generation.
#[cfg(not(target_arch = "wasm32"))]
pub(crate) struct ContributionExtent {
    views: Option<SecondarySet>,
    replacement: SecondaryResize,
}

#[cfg(not(target_arch = "wasm32"))]
impl ContributionExtent {
    pub(crate) fn publish(
        self,
        prepared: &mut PreparedSynthetic,
        contribution: &mut dyn FeatureEntry,
    ) {
        if let Some(views) = self.views {
            prepared.publish_secondary_extent(views);
        }
        let graph = self.replacement.publish(contribution);
        let owners = crate::timing::ContributionOwners::of(contribution, &graph);
        prepared.set_contribution_owners(owners);
        prepared.set_effect_graph(graph);
    }
}

impl TargetPreparation {
    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn resize_contribution(
        &mut self,
        request: ContributionResize,
    ) -> Result<ContributionExtent, FrameError> {
        let ContributionResize { extents, job } = request;
        let TargetInputs::ThreeD(inputs) = &mut self.inputs else {
            unreachable!("secondary views belong to 3D scenes");
        };
        let views = extents
            .as_deref()
            .map(|extents| inputs.resize_secondary(extents));
        let replacement = job(views.as_ref().map(SecondarySet::handles))?;
        replacement
            .graph
            .validate()
            .map_err(FrameError::EffectGraph)?;
        replacement
            .graph
            .validate_draw_targets(&self.capabilities, |index| {
                replacement.draw_targets.get(&index)
            })
            .map_err(FrameError::EffectGraph)?;
        inputs.effect_graph.clone_from(&replacement.graph);
        Ok(ContributionExtent { views, replacement })
    }

    pub(crate) fn new(prepared: &PreparedRenderer) -> Self {
        let (inputs, timing) = match prepared {
            PreparedRenderer::ThreeD(scene) => (
                TargetInputs::ThreeD(Solid::new(scene.target_inputs())),
                Some(scene.timing_layout()),
            ),
            PreparedRenderer::TwoD(scene) => {
                (TargetInputs::TwoD(Box::new(scene.target_inputs())), None)
            }
        };
        Self {
            inputs,
            timing,
            capabilities: prepared.capabilities().clone(),
            sprite_passes: prepared.sprite_pass_count(),
            copy_depth: false,
            destination: Destination::default(),
        }
    }

    /// The same slots, for pictures that are shown there.
    pub(crate) fn shown_on(mut self, destination: Destination) -> Self {
        if destination.whole
            && let TargetInputs::ThreeD(inputs) = &mut self.inputs
        {
            inputs.always_whole();
        }
        self.destination = destination;
        self
    }

    /// The same slots, able to copy their depth beside a captured picture.
    pub(crate) fn with_depth_copy(mut self, copy_depth: bool) -> Self {
        self.copy_depth = copy_depth;
        self
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn bind_presenter(
        &self,
        slots: &mut [FrameSlot],
        presenter: &SurfacePresenter,
    ) -> Result<(), FrameError> {
        let device = self.capabilities.device();
        for slot in slots {
            slot.bind(|target| {
                let binding =
                    match (&self.inputs, target) {
                        (TargetInputs::TwoD(_), FrameTarget::TwoD(target)) => presenter
                            .bind_output(device, self.capabilities.generation(), target.output()),
                        (TargetInputs::ThreeD(inputs), FrameTarget::ThreeD(target)) => {
                            target
                                .bind_surface_graph_with_inputs(inputs, presenter.profile())
                                .map_err(|error| FrameError::gpu("merged surface graph", error))?;
                            presenter.bind_target(device, target)
                        }
                        _ => unreachable!("targets come from the same preparation"),
                    }
                    .map_err(|error| FrameError::gpu("replacement surface binding", error))?;
                Ok(Some(binding))
            })?;
        }
        Ok(())
    }
}

pub(crate) fn bind_presenter(
    prepared: &PreparedRenderer,
    slots: &mut [FrameSlot],
    presenter: Option<&SurfacePresenter>,
) -> Result<(), FrameError> {
    for slot in slots {
        slot.bind(|target| target.bind_presenter(prepared, presenter))?;
    }
    Ok(())
}

pub(crate) fn prepare_slots(
    prepared: &PreparedRenderer,
    queue: &wgpu::Queue,
    extent: [u32; 2],
    destination: Destination,
) -> Result<Vec<FrameSlot>, FrameError> {
    prepare_capture_slots(
        prepared,
        queue,
        extent,
        destination,
        if matches!(prepared, PreparedRenderer::TwoD(_))
            && destination
                .profile
                .is_some_and(|profile| profile.format == wgpu::TextureFormat::Rgba16Float)
        {
            CaptureSource::Edr
        } else {
            CaptureSource::Sdr
        },
    )
}

pub(crate) fn prepare_capture_slots(
    prepared: &PreparedRenderer,
    queue: &wgpu::Queue,
    extent: [u32; 2],
    destination: Destination,
    source: CaptureSource,
) -> Result<Vec<FrameSlot>, FrameError> {
    TargetPreparation::new(prepared)
        .shown_on(destination)
        .prepare_slots(queue, extent, source, None, None)
}

impl TargetPreparation {
    pub(crate) fn prepare_slots(
        &self,
        queue: &wgpu::Queue,
        extent: [u32; 2],
        source: CaptureSource,
        cancel: Option<&AtomicBool>,
        capture_limits: Option<CaptureLimits>,
    ) -> Result<Vec<FrameSlot>, FrameError> {
        let mut ring = crate::graph::ViewGraphSlot::ring(self.capabilities.key());
        self.prepare_view(queue, extent, source, cancel, capture_limits, &mut ring)
    }

    /// The caller orders all panes of this world before moving on to the next flight.
    pub(crate) fn prepare_view(
        &self,
        queue: &wgpu::Queue,
        extent: [u32; 2],
        source: CaptureSource,
        cancel: Option<&AtomicBool>,
        capture_limits: Option<CaptureLimits>,
        ring: &mut [crate::graph::ViewGraphSlot; IN_FLIGHT],
    ) -> Result<Vec<FrameSlot>, FrameError> {
        let capabilities = &self.capabilities;
        let mut targets: Vec<(FrameTarget, _, u32)> = Vec::with_capacity(IN_FLIGHT);
        for flight in ring {
            if cancel.is_some_and(|flag| flag.load(Ordering::Acquire)) {
                return Err(FrameError::InvalidState("target preparation cancelled"));
            }
            let (target, timing_layout, passes) = match &self.inputs {
                TargetInputs::ThreeD(prepared) => {
                    let compiled = prepared
                        .compile_graph(extent[0], extent[1], source, None)
                        .map_err(|error| FrameError::gpu("scene target", error))?;
                    if let Some(limits) = capture_limits {
                        limits.validate(compiled.capture_extent(), source)?;
                    }
                    let observed = if self.copy_depth {
                        select_forward_observation_for_capabilities(
                            ForwardObservationRequest::DEPTH,
                            capabilities,
                            true,
                            false,
                        )
                    } else {
                        ForwardObservationSelection::default()
                    };
                    let mut target = OffscreenTarget::from_compiled_graph_with_observation(
                        capabilities.device(),
                        prepared,
                        extent,
                        compiled,
                        observed,
                        Some(flight),
                    )
                    .map_err(|error| FrameError::gpu("scene target", error))?;
                    if let Some((first, _, _)) = targets.first() {
                        target.share_view_history(prepared, first.require_3d()?);
                    }
                    let timing_layout = self
                        .timing
                        .map(|layout| target.timing_layout(layout, false));
                    let tick_passes = u32::try_from(prepared.effect_graph.tick_passes.len())
                        .map_err(|_| {
                            FrameError::Render(crate::error::RenderError::EffectPassCount)
                        })?;
                    let passes = target.timed_pass_count().saturating_add(tick_passes);
                    (
                        FrameTarget::ThreeD(Solid::new(target)),
                        timing_layout,
                        passes,
                    )
                }
                TargetInputs::TwoD(prepared) => {
                    if let Some(limits) = capture_limits {
                        limits.validate(extent, source)?;
                    }
                    let target =
                        SpriteTarget::prepare(prepared, extent, source, self.destination.profile)
                            .map_err(|error| FrameError::gpu("sprite target", error))?;
                    (
                        FrameTarget::TwoD(Box::new(target)),
                        None,
                        self.sprite_passes,
                    )
                }
            };
            targets.push((
                target,
                timing_layout,
                passes + u32::from(self.destination.surface),
            ));
        }
        let timings = GpuTimings::for_slots(
            capabilities,
            queue,
            std::array::from_fn::<_, IN_FLIGHT, _>(|index| targets[index].2),
        )
        .map_err(|error| FrameError::gpu("scene timings", error))?;
        let mut slots = Vec::with_capacity(IN_FLIGHT);
        for ((target, timing_layout, _), timings) in targets.into_iter().zip(timings) {
            slots.push(FrameSlot::new(
                target,
                timing_layout,
                timings,
                capabilities.device(),
            ));
        }
        Ok(slots)
    }
}
