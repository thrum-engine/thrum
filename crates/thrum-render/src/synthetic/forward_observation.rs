//! Forward opaque depth and winning-primitive identity observation seam.
//!
//! Applies the selected variant and forwards code ranges into caller-lent buffers.
//! Captures the winning
//! forward depth (`Depth32Float`) and optional primitive code (`R32Uint`) after
//! the last opaque draw and before later effects, reconstruction or native work.

use super::{
    ActiveForwardObservation, CompiledPass, DEPTH_FORMAT, OffscreenTarget, PixelReadback,
    PreparedSynthetic, RenderError, SceneContext,
};
use crate::features::entry::FeatureEntry;
use crate::features::observation::{
    ForwardIdentityDemand, ForwardIdentityGrant, ForwardObservationFrame,
    ForwardObservationPlaneLayout, ForwardObservationRefusal, ForwardObservationRequest,
    ForwardObservationResult, ForwardObservationSelection, IDENTITY_FORMAT,
};
use crate::timing::GpuTimings;

impl OffscreenTarget {
    /// Prepare a target armed for optional forward depth and/or winning-primitive
    /// identity observation. Unselected frames in an armed target still run the
    /// ordinary graph and retain transient day depth on Apple Tile.
    ///
    /// # Errors
    /// Refuses invalid extents or a foreign device, as [`Self::new`].
    pub fn with_forward_observation(
        device: &wgpu::Device,
        prepared: &PreparedSynthetic,
        width: u32,
        height: u32,
        capture_source: super::CaptureSource,
        request: ForwardObservationRequest,
        contributor_supports_identity: bool,
    ) -> Result<(Self, ForwardObservationSelection), RenderError> {
        let inputs = prepared.target_inputs();
        if !inputs.capabilities.matches(device) {
            return Err(RenderError::StaleTarget);
        }
        let selection =
            prepared.forward_observation_selection(request, contributor_supports_identity);
        let compiled = inputs.compile_graph(width, height, capture_source, None)?;
        let target = Self::from_compiled_graph_with_observation(
            device,
            &inputs,
            [width, height],
            compiled,
            selection,
            None,
        )?;
        Ok((target, selection))
    }

    /// Forward observation layers admitted when this target was prepared.
    #[must_use]
    pub fn forward_observation_selection(&self) -> ForwardObservationSelection {
        self.observation
            .as_ref()
            .map_or_else(ForwardObservationSelection::default, |obs| obs.selection)
    }

    pub(crate) fn identity_view(&self) -> Option<&wgpu::TextureView> {
        self.observation
            .as_ref()?
            .identity_texture
            .as_ref()
            .map(|(_, view)| view)
    }

    pub(crate) fn identity_texture(&self) -> Option<&wgpu::Texture> {
        self.observation
            .as_ref()?
            .identity_texture
            .as_ref()
            .map(|(texture, _)| texture)
    }
}

impl SceneContext<'_> {
    pub(super) fn forward_identity(&mut self, pass: &CompiledPass) -> Result<(), RenderError> {
        self.prepared.encode_forward_identity(
            self.encoder,
            self.target,
            self.graph_ids,
            pass,
            self.timings.as_deref_mut(),
            self.contribution.as_deref(),
            self.exposure_side,
        )
    }

    pub(super) fn forward_observation_copy(&mut self) -> Result<(), RenderError> {
        let obs = self
            .observation
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let extent = self.target.extent();
        let copy_size = wgpu::Extent3d {
            width: extent[0],
            height: extent[1],
            depth_or_array_layers: 1,
        };
        if let Some((buffer, offset, layout)) = obs.depth {
            let depth_texture = self.target.depth.texture();
            self.encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: depth_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::DepthOnly,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(layout.bytes_per_row),
                        rows_per_image: Some(extent[1]),
                    },
                },
                copy_size,
            );
        }
        if let Some((buffer, offset, layout)) = obs.identity {
            let identity_texture = self
                .target
                .identity_texture()
                .ok_or(RenderError::GraphPassMismatch)?;
            self.encoder.copy_texture_to_buffer(
                wgpu::TexelCopyTextureInfo {
                    texture: identity_texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                wgpu::TexelCopyBufferInfo {
                    buffer,
                    layout: wgpu::TexelCopyBufferLayout {
                        offset,
                        bytes_per_row: Some(layout.bytes_per_row),
                        rows_per_image: Some(extent[1]),
                    },
                },
                copy_size,
            );
        }
        Ok(())
    }
}

impl PreparedSynthetic {
    /// Collect code-range demands from participating opaque contributors for the
    /// next main-view forward identity draw, in original draw order.
    #[must_use]
    pub fn collect_forward_identity_demands(
        &self,
        target: &OffscreenTarget,
        contribution: &dyn FeatureEntry,
    ) -> Vec<ForwardIdentityDemand> {
        let frame = self.contribution_frame(target.drawn);
        let mut demands = Vec::new();
        contribution.collect_forward_identity_demands(&frame, &mut demands);
        demands
    }

    /// Encode the scene with an optional caller-lent forward depth and/or identity
    /// copy destination.
    ///
    /// A refused identity layer leaves a valid depth request and the normal frame
    /// available. Unselected frames in an armed generation run the ordinary graph.
    ///
    /// # Errors
    /// Refuses a stale target/device generation, invalid readback or timing capacity.
    #[expect(
        clippy::too_many_arguments,
        reason = "mirrors encode_contributed with an optional caller-lent observation destination"
    )]
    pub fn encode_with_forward_observation(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        generation: u64,
        target: &OffscreenTarget,
        timings: Option<&mut GpuTimings>,
        readback: Option<&mut PixelReadback>,
        contribution: Option<&mut (dyn FeatureEntry + 'static)>,
        observation: Option<ForwardObservationFrame<'_>>,
    ) -> Result<ForwardObservationResult, RenderError> {
        self.encode_contributed_with_observation(
            encoder,
            generation,
            target,
            timings,
            readback,
            contribution,
            None,
            None,
            None,
            observation,
        )
    }

    /// Coordinator recording seam combining contributions, native providers (such as
    /// MetalFX), interface overlays and an optional caller-lent forward observation
    /// destination in one submission.
    ///
    /// # Errors
    /// Refuses a stale target/device generation, invalid readback or timing capacity.
    #[expect(
        clippy::too_many_arguments,
        reason = "coordinator recording seam uniting contributed, native, interface and observation paths"
    )]
    pub(crate) fn encode_contributed_with_observation(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        generation: u64,
        target: &OffscreenTarget,
        timings: Option<&mut GpuTimings>,
        readback: Option<&mut PixelReadback>,
        mut contribution: Option<&mut (dyn FeatureEntry + 'static)>,
        native: Option<&super::NativeFrame>,
        segments: Option<&mut Vec<wgpu::CommandBuffer>>,
        interface: Option<&crate::sprite::interface::PreparedInterface>,
        observation: Option<ForwardObservationFrame<'_>>,
    ) -> Result<ForwardObservationResult, RenderError> {
        if let Some(readback) = readback.as_deref() {
            target.check_readback(readback)?;
        }
        let attachment_extent = target.extent();
        let active_rect = target.forward_rect();
        let limits = self.capabilities.limits();
        let mut selection = ForwardObservationSelection::default();
        let mut depth_copy = None;
        let mut identity_copy = None;

        if let Some(frame) = observation {
            let request = frame.destination.request;
            if request.any() {
                let armed = target.forward_observation_selection();
                if request.wants_depth() {
                    if !armed.depth {
                        selection.depth_refusal = Some(
                            armed
                                .depth_refusal
                                .unwrap_or(ForwardObservationRefusal::VariantNotPrepared),
                        );
                    } else if let Some((buffer, offset)) = frame.destination.depth {
                        match ForwardObservationPlaneLayout::new(
                            attachment_extent,
                            active_rect,
                            DEPTH_FORMAT,
                            limits,
                        )
                        .and_then(|layout| {
                            layout.validate_destination(buffer, offset)?;
                            Ok(layout)
                        }) {
                            Ok(layout) => {
                                selection.depth = true;
                                depth_copy = Some((buffer, offset, layout));
                            }
                            Err(reason) => {
                                selection.depth_refusal = Some(reason);
                            }
                        }
                    } else {
                        selection.depth_refusal =
                            Some(ForwardObservationRefusal::InvalidDestination);
                    }
                }

                if request.wants_identity() {
                    if let Some(reason) = selection.depth_refusal {
                        selection.identity_refusal = Some(reason);
                    } else if !armed.identity {
                        selection.identity_refusal = Some(
                            armed
                                .identity_refusal
                                .unwrap_or(ForwardObservationRefusal::VariantNotPrepared),
                        );
                    } else if contribution
                        .as_deref()
                        .is_some_and(|c| !c.supports_forward_identity())
                    {
                        selection.identity_refusal =
                            Some(ForwardObservationRefusal::UnsupportedOpaqueContributor);
                    } else if let Some((buffer, offset)) = frame.destination.identity {
                        let layout_result = ForwardObservationPlaneLayout::new(
                            attachment_extent,
                            active_rect,
                            IDENTITY_FORMAT,
                            limits,
                        )
                        .and_then(|layout| {
                            layout.validate_destination(buffer, offset)?;
                            if let Some((depth_buf, depth_off, depth_layout)) = depth_copy
                                && *depth_buf == *buffer
                            {
                                let depth_end = depth_off + depth_layout.byte_size;
                                let id_end = offset + layout.byte_size;
                                if depth_off < id_end && offset < depth_end {
                                    return Err(ForwardObservationRefusal::InvalidDestination);
                                }
                            }
                            ForwardIdentityGrant::validate_disjoint(frame.grants)?;
                            Ok(layout)
                        });
                        match layout_result {
                            Ok(layout) => {
                                let grant_result = if let Some(contrib) =
                                    contribution.as_deref_mut()
                                {
                                    let mut remaining = frame.grants;
                                    match contrib.apply_forward_identity_grants(&mut remaining) {
                                        Ok(()) if remaining.is_empty() => Ok(()),
                                        Ok(()) => {
                                            contrib.clear_forward_identity_grants();
                                            Err(ForwardObservationRefusal::InvalidCodeGrant)
                                        }
                                        Err(reason) => {
                                            contrib.clear_forward_identity_grants();
                                            Err(reason)
                                        }
                                    }
                                } else if frame.grants.is_empty() {
                                    Ok(())
                                } else {
                                    Err(ForwardObservationRefusal::InvalidCodeGrant)
                                };
                                match grant_result {
                                    Ok(()) => {
                                        selection.identity = true;
                                        identity_copy = Some((buffer, offset, layout));
                                    }
                                    Err(reason) => {
                                        selection.identity_refusal = Some(reason);
                                    }
                                }
                            }
                            Err(reason) => {
                                selection.identity_refusal = Some(reason);
                            }
                        }
                    } else {
                        selection.identity_refusal =
                            Some(ForwardObservationRefusal::InvalidDestination);
                    }
                }
            }
        }

        if !selection.identity
            && let Some(contrib) = contribution.as_deref_mut()
        {
            contrib.clear_forward_identity_grants();
        }

        let active_observation =
            (depth_copy.is_some() || identity_copy.is_some()).then_some(ActiveForwardObservation {
                depth: depth_copy,
                identity: identity_copy,
            });
        self.encode_inner(
            encoder,
            generation,
            target,
            timings,
            readback,
            contribution,
            native,
            segments,
            interface,
            active_observation,
        )?;
        Ok(ForwardObservationResult {
            selection,
            attachment_extent,
            active_rect,
            depth: depth_copy.map(|(_, _, layout)| layout),
            identity: identity_copy.map(|(_, _, layout)| layout),
        })
    }
}

#[cfg(test)]
mod tests;
