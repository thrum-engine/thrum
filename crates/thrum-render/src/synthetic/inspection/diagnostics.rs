use crate::features::shadow::SecondaryShadowCascade;
use crate::features::shadow::bounds::ShadowBounds;
use crate::{
    error::RenderError,
    synthetic::{PreparedSynthetic, RayBuildProbe, RayStructureInstance},
};

impl PreparedSynthetic {
    /// Exact forward source used by a diagnostic probe of the composed operations.
    #[must_use]
    pub fn forward_source_for_probe(&self) -> &str {
        &self.surface.shader_source
    }

    /// Inspect the prepared caster volumes, including the independent height-map volume.
    #[must_use]
    pub fn ray_inspection_shadow_volumes(
        &self,
        bounds: Option<ShadowBounds>,
    ) -> Vec<SecondaryShadowCascade> {
        self.shadow
            .as_ref()
            .map_or_else(Vec::new, |shadow| shadow.inspection_volumes(bounds))
    }

    /// Inspect the last recorded list, including from an abandoned encoder.
    #[must_use]
    pub fn ray_structure_instances(&self) -> Option<Vec<RayStructureInstance>> {
        self.ray_structure.as_ref()?.recorded_instances()
    }

    /// Bind the scene structure to a diagnostic pipeline at binding zero.
    /// The caller records its ray query after the prepared graph's build.
    #[must_use]
    pub fn ray_structure_probe_group(
        &self,
        layout: &wgpu::BindGroupLayout,
    ) -> Option<wgpu::BindGroup> {
        self.ray_structure
            .as_ref()?
            .with_tlas(|tlas| {
                Ok(self
                    .capabilities
                    .device()
                    .create_bind_group(&wgpu::BindGroupDescriptor {
                        label: Some("scene structure probe"),
                        layout,
                        entries: &[wgpu::BindGroupEntry {
                            binding: 0,
                            resource: tlas.as_binding(),
                        }],
                    }))
            })
            .ok()
    }

    /// The count of mesh structures allocated for the current arena rows.
    #[must_use]
    pub fn ray_mesh_structure_count(&self) -> usize {
        self.mesh_arena.mesh_structures().len()
    }

    /// Vertex, index and instance buffer usages in that order.
    ///
    /// # Panics
    /// A prepared scene must have its arena buffers.
    #[must_use]
    pub fn ray_structure_input_usages(&self) -> [wgpu::BufferUsages; 3] {
        let buffers = self.mesh_arena.buffers().expect("prepared mesh arena");
        [
            buffers.vertices.usage(),
            buffers.indices.usage(),
            self.instance_upload.buffer().usage(),
        ]
    }

    /// Record just the production structure build for a contended cost measurement.
    ///
    /// # Errors
    /// Refuses a scene without a structure build.
    pub fn encode_ray_structure_measurement(
        &self,
        encoder: &mut wgpu::CommandEncoder,
    ) -> Result<(), RenderError> {
        self.record_ray_structure(encoder, None)
    }

    pub(crate) fn observe_ray_mesh_builds(&mut self) -> Option<RayBuildProbe> {
        self.ray_structure
            .as_mut()?
            .observe(self.capabilities.site())
    }

    pub(in crate::synthetic) fn ray_build_probe(&self) -> Option<RayBuildProbe> {
        self.ray_structure.as_ref()?.probe()
    }
}
