//! Adapt a declared graph to one admitted device and its attachment views.
use super::{
    CompiledGraph, FrameGraph, GraphError, PipelineKey, ResourceDescriptor,
    resource::{TextureKind, validate_storage_textures},
};
use crate::capabilities::DeviceContext;
use std::collections::BTreeSet;

impl FrameGraph {
    pub(crate) fn for_device(capabilities: &DeviceContext) -> Self {
        #[cfg(not(feature = "test-support"))]
        {
            let _ = capabilities;
            Self::default()
        }
        #[cfg(feature = "test-support")]
        Self {
            audit: Some(capabilities.graphs.clone()),
            ..Self::default()
        }
    }

    /// Compile against the immutable capability record of the target generation.
    /// Use this for device-bound graphs; `compile` alone validates topology only.
    /// # Errors
    /// Refuses unsupported extents, storage formats/counts and invalid declarations.
    pub fn compile_with_capabilities(
        &self,
        capabilities: &DeviceContext,
        prepared: &BTreeSet<PipelineKey>,
    ) -> Result<CompiledGraph, GraphError> {
        self.validate_capabilities(capabilities)?;
        self.compile(capabilities.generation(), prepared)
    }

    /// Validate texture accesses against enabled generation facts, without probing
    /// the device. Surface variants share this preparation-time validation.
    /// # Errors
    /// Refuses invalid declarations and unsupported texture extents/storage access.
    pub fn validate_capabilities(&self, capabilities: &DeviceContext) -> Result<(), GraphError> {
        self.validate_texture_support(capabilities.limits(), capabilities.features())
    }

    /// Validate texture declarations against target limits and enabled WebGPU features.
    ///
    /// # Errors
    /// Refuses invalid declarations and unsupported texture extents or storage access.
    pub fn validate_texture_support(
        &self,
        limits: &wgpu::Limits,
        features: wgpu::Features,
    ) -> Result<(), GraphError> {
        self.validate_declarations()?;
        for resource in &self.resources {
            if let ResourceDescriptor::Texture {
                dimension,
                width,
                height,
                layers,
                ..
            } = resource.descriptor
            {
                let limit = if matches!(dimension, TextureKind::D3 { .. }) {
                    limits.max_texture_dimension_3d
                } else {
                    limits.max_texture_dimension_2d
                };
                if width > limit
                    || height > limit
                    || dimension.depth() > limit
                    || layers > limits.max_texture_array_layers
                {
                    return Err(GraphError::TextureExtentLimit);
                }
            }
        }
        for (pass, declaration) in self.passes.iter().enumerate() {
            validate_storage_textures(
                declaration.accesses.iter().map(|access| {
                    (
                        &self.resources[access.resource.index()].descriptor,
                        access.kind,
                    )
                }),
                limits,
                features,
                pass,
            )?;
        }
        Ok(())
    }
}

impl super::CompiledPass {
    pub(crate) fn single_color_attachment<'a>(
        &'a self,
        view: &'a wgpu::TextureView,
        clear: wgpu::Color,
    ) -> Option<super::GraphColorAttachment<'a>> {
        let [attachment] = self.attachments.as_slice() else {
            return None;
        };
        Some(super::GraphColorAttachment {
            resource: &attachment.resource,
            range: attachment.range.clone(),
            view,
            clear,
        })
    }
}
