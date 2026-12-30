//! Feature upload and compute resources, including admitted ray queries.
use crate::{
    error::RenderError,
    features::effect::EffectResources,
    graph::{
        Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
        ResourceId, ResourceScope,
    },
    pass_key::{PassKey, PipelineRole},
    synthetic::{SyntheticTargetInputs, raytrace},
};
use std::collections::BTreeSet;

/// Extent of each contribution token resource. Tokens only order the contribution passes before
/// forward for resources the contribution owns; they are not those resources' extent, memory or
/// hazard evidence.
const CONTRIBUTION_TOKEN_BYTES: u64 = 4;

/// Resources the graph declares for this picture's ray queries.
pub(super) struct RayInputs {
    /// The hardware's own structure.
    pub(super) structure: Option<ResourceId>,
    /// The engine's trees, for a shader.
    tree: Option<ResourceId>,
}

/// The inputs shared by the forward, shadow, surface and receiver passes.
/// Publish exactly the reads that came from this contribution.
pub(super) struct ContributionInputs {
    pub(super) effect_resources: EffectResources,
    pub(super) rays: RayInputs,
    pub(super) reads: Vec<Access>,
}

impl RayInputs {
    /// Match the reader to the producer chosen for hit radiance.
    pub(super) fn probe_read(&self) -> Result<Access, RenderError> {
        Ok(match (&self.tree, &self.structure) {
            (Some(tree), _) => Access::new(tree.clone(), 0..1, AccessKind::StorageRead),
            (None, Some(structure)) => Access::new(structure.clone(), 0..1, AccessKind::RayQuery),
            (None, None) => return Err(RenderError::GraphPassMismatch),
        })
    }
}

impl SyntheticTargetInputs {
    pub(super) fn contribution_key(&self) -> PipelineKey {
        PipelineRole::ContributionCompute.key(self.key)
    }

    /// Declare the contribution's upload and compute passes before forward; forward reads what
    /// they write, so the graph orders them, and the compute pass is timed like any other.
    pub(super) fn append_contribution(
        &self,
        graph: &mut FrameGraph,
        prepared_keys: &mut BTreeSet<PipelineKey>,
        mesh: &[Access; 2],
        overlay_inputs: &[Access],
    ) -> Result<ContributionInputs, RenderError> {
        let mut accesses = Vec::new();
        let passes = self.contribution_passes;
        let token = |graph: &mut FrameGraph, usage| {
            graph.resource(
                ResourceDescriptor::Buffer {
                    bytes: CONTRIBUTION_TOKEN_BYTES,
                    usage,
                },
                ResourceScope::Imported { initialized: true },
            )
        };
        let (upload, products) = if passes.upload {
            let products = token(
                graph,
                wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::STORAGE
                    | if self.ray_demand {
                        wgpu::BufferUsages::BLAS_INPUT
                    } else {
                        wgpu::BufferUsages::empty()
                    },
            )?;
            let upload = graph.declare(
                PassKey::ContributionUpload,
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: None,
                    accesses: vec![Access::new(
                        products.clone(),
                        0..CONTRIBUTION_TOKEN_BYTES,
                        AccessKind::CopyWrite,
                    )],
                    external_side_effect: false,
                },
            );
            accesses.push(Access::new(
                products.clone(),
                0..CONTRIBUTION_TOKEN_BYTES,
                AccessKind::StorageRead,
            ));
            (Some(upload), Some(products))
        } else {
            (None, None)
        };
        let rays = RayInputs {
            structure: self
                .ray_structure
                .then(|| {
                    let input = products.as_ref().map(|products| {
                        Access::new(
                            products.clone(),
                            0..CONTRIBUTION_TOKEN_BYTES,
                            AccessKind::AccelerationInput,
                        )
                    });
                    raytrace::append_graph(graph, mesh, input)
                })
                .transpose()?,
            tree: (self.ray_tree)
                .then(|| raytrace::compute::append_graph(graph, upload))
                .transpose()?,
        };
        if passes.compute {
            let draws = token(
                graph,
                wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::INDIRECT,
            )?;
            let mut compute = vec![Access::new(
                draws.clone(),
                0..CONTRIBUTION_TOKEN_BYTES,
                AccessKind::StorageWrite,
            )];
            if let Some(products) = products {
                compute.push(Access::new(
                    products,
                    0..CONTRIBUTION_TOKEN_BYTES,
                    AccessKind::StorageRead,
                ));
            }
            prepared_keys.insert(self.contribution_key());
            graph.declare(
                PassKey::ContributionCompute,
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: Some(self.contribution_key()),
                    accesses: compute,
                    external_side_effect: false,
                },
            );
            accesses.push(Access::new(
                draws,
                0..CONTRIBUTION_TOKEN_BYTES,
                AccessKind::IndirectRead,
            ));
        }
        let resources = self
            .effect_graph
            .append(graph, self.key, prepared_keys, overlay_inputs)?;
        if let Some(upload) = upload {
            for &draw in &resources.simulate_draws {
                graph.dependency(upload, draw)?;
            }
        }
        self.effect_graph
            .validate_draw_formats(&self.capabilities)?;
        self.effect_graph.validate_tick_texture_support(
            self.capabilities.limits(),
            self.capabilities.features(),
        )?;
        accesses.extend_from_slice(&resources.opaque_reads);
        Ok(ContributionInputs {
            effect_resources: resources,
            rays,
            reads: accesses,
        })
    }
}
