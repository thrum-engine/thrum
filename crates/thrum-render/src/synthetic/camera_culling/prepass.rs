//! Occlusion's private prepass image and its visible list. A slot keeps them together.

use crate::{
    error::RenderError,
    graph::{GraphDepthAttachment, ResourceId},
    pass_key::PassKey,
    synthetic::{forward::bindings::VISIBLE_BINDING, recording::PassRecording},
    visibility::{OcclusionTarget, VisibilityTarget},
};
/// Graph and timing name of Occlusion's depth-only prepass.
pub(crate) const DEPTH_PREPASS_PASS: &str = PassKey::DepthPrepass.constant_name();

/// One frame slot's prepass list, its pyramid, the private depth the
/// prepass draws, and the view group that reads the prepass list.
pub(in crate::synthetic) struct PrepassCulling {
    target: OcclusionTarget,
    view_bind_group: wgpu::BindGroup,
    depth: wgpu::TextureView,
}

/// Occlusion only: the prepass view group, the forward entries with the
/// prepass list in place of the final one.
pub(in crate::synthetic) fn prepass_view_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    entries: &[wgpu::BindGroupEntry<'_>],
    target: Option<OcclusionTarget>,
    depth: Option<(ResourceId, wgpu::TextureView)>,
) -> Option<PrepassCulling> {
    let (target, (_, depth)) = target.zip(depth)?;
    let entries: Vec<_> = entries
        .iter()
        .map(|entry| match entry.binding {
            VISIBLE_BINDING => wgpu::BindGroupEntry {
                binding: VISIBLE_BINDING,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: target.prepass().visible(),
                    offset: 0,
                    size: match &entry.resource {
                        wgpu::BindingResource::Buffer(binding) => binding.size,
                        _ => None,
                    },
                }),
            },
            _ => entry.clone(),
        })
        .collect();
    let view_bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("synthetic prepass view and target aux"),
        layout,
        entries: &entries,
    });
    Some(PrepassCulling {
        target,
        view_bind_group,
        depth,
    })
}

impl PrepassCulling {
    pub(super) fn visible(&self) -> &VisibilityTarget {
        self.target.prepass()
    }

    pub(super) fn pyramid(&self) -> &OcclusionTarget {
        &self.target
    }

    pub(super) fn group(&self) -> &wgpu::BindGroup {
        &self.view_bind_group
    }

    pub(super) fn begin<'a>(
        &self,
        recording: PassRecording<'a>,
        resource: &ResourceId,
    ) -> Result<wgpu::RenderPass<'a>, RenderError> {
        recording.render(
            [],
            Some(GraphDepthAttachment {
                resource,
                range: 0..1,
                view: &self.depth,
                clear: 0.0,
                renewed: false,
            }),
        )
    }
}
