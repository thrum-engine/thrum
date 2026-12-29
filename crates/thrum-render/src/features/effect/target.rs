//! Effect bindings for one frame target. Graph and timing labels come from
//! the same declarations, including effects skipped in a particular frame.

use super::{
    after_opaque::{AfterOpaqueImages, AfterOpaqueKind},
    declaration::EffectGraph,
};
use crate::{
    error::RenderError,
    graph::{GraphTextures, ResourceId},
};
use std::sync::Arc;

pub(crate) struct TargetEffects {
    groups: Vec<wgpu::BindGroup>,
    names: Vec<Arc<str>>,
}

impl TargetEffects {
    pub(crate) fn has_late_pass(&self) -> bool {
        !self.groups.is_empty()
    }

    pub(crate) fn names(&self) -> &[Arc<str>] {
        &self.names
    }

    pub(crate) fn inputs(&self, index: usize) -> Result<&wgpu::BindGroup, RenderError> {
        self.groups.get(index).ok_or(RenderError::GraphPassMismatch)
    }

    pub(crate) fn new(
        device: &wgpu::Device,
        graph: &EffectGraph,
        textures: &GraphTextures,
        scene: &ResourceId,
        depth: &wgpu::TextureView,
        refraction: Option<&ResourceId>,
        images: &[Vec<ResourceId>],
    ) -> Result<Self, RenderError> {
        let copy = refraction
            .map(|id| texture_view(textures, id))
            .transpose()?;
        let images_at = |index: usize| {
            images
                .get(index)
                .map(Vec::as_slice)
                .ok_or(RenderError::GraphPassMismatch)
        };
        let groups = graph
            .after_opaque
            .iter()
            .enumerate()
            .map(|(index, declaration)| {
                let layout = declaration.input_layout(device);
                let (source, images) = match declaration.images {
                    AfterOpaqueImages::None => (None, &[][..]),
                    AfterOpaqueImages::Capture(_) => {
                        (Some(texture_view(textures, scene)?), images_at(index)?)
                    }
                    AfterOpaqueImages::Sample { producer, .. } => (None, images_at(producer)?),
                };
                let views = images
                    .iter()
                    .map(|id| texture_view(textures, id))
                    .collect::<Result<Vec<_>, _>>()?;
                let mut entries = Vec::new();
                if declaration.depth {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(depth),
                    });
                }
                if declaration.refraction {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(
                            copy.as_ref().ok_or(RenderError::GraphPassMismatch)?,
                        ),
                    });
                }
                if let Some(view) = &source {
                    entries.push(wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(view),
                    });
                }
                entries.extend((AfterOpaqueImages::FIRST_IMAGE..).zip(&views).map(
                    |(binding, view)| wgpu::BindGroupEntry {
                        binding,
                        resource: wgpu::BindingResource::TextureView(view),
                    },
                ));
                Ok(device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some(&declaration.name),
                    layout: &layout,
                    entries: &entries,
                }))
            })
            .collect::<Result<_, RenderError>>()?;
        let names = graph
            .passes
            .iter()
            .enumerate()
            .map(|(index, pass)| pass.label(index))
            .chain(
                graph
                    .after_opaque
                    .iter()
                    .enumerate()
                    .filter(|(_, pass)| pass.kind == AfterOpaqueKind::Compute)
                    .map(|(index, pass)| pass.label(index)),
            )
            .map(Arc::from)
            .collect();
        Ok(Self { groups, names })
    }
}

fn texture_view(
    textures: &GraphTextures,
    id: &ResourceId,
) -> Result<wgpu::TextureView, RenderError> {
    textures
        .texture(id)
        .map(|texture| texture.create_view(&wgpu::TextureViewDescriptor::default()))
        .ok_or(RenderError::GraphPassMismatch)
}
