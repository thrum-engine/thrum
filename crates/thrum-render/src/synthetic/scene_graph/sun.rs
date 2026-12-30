//! Shadow producers own the map layers and the corresponding sampling reads.
use super::geometry::GeometryReads;
use crate::{
    error::RenderError,
    graph::{
        Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
        ResourceId, ResourceScope,
    },
    pass_key::PassKey,
    synthetic::{SyntheticTargetInputs, history_gpu, shadow},
};
use std::collections::BTreeSet;

const SUN_MAPS_OWNER: u64 = 0x5355_4e4d;

pub(super) struct SunPasses {
    pub(super) maps: ResourceId,
    pub(super) counted: Vec<ResourceId>,
    sample: ResourceId,
    cascades: u32,
    outlines: u32,
}

impl SunPasses {
    pub(super) fn samples(&self) -> impl Iterator<Item = Access> {
        let uniform = Access::new(
            self.sample.clone(),
            0..shadow::SAMPLE_BYTES as u64,
            AccessKind::UniformRead,
        );
        let layers = shadow::drawing_layers(self.cascades, self.outlines).map(|index| {
            Access::new(
                self.maps.clone(),
                u64::from(index)..u64::from(index + 1),
                AccessKind::SampledRead,
            )
        });
        std::iter::once(uniform).chain(layers)
    }
}

impl SyntheticTargetInputs {
    /// Every Sun depth pass. Returns the depth maps and the draw arguments of the caster lists
    /// that are counted, in [`Self::counted_suns`]' order.
    pub(super) fn append_shadow_passes(
        &self,
        graph: &mut FrameGraph,
        instance: &ResourceId,
        geometry: &GeometryReads,
        prepared_keys: &mut BTreeSet<PipelineKey>,
        (contribution_reads, simulate_draws): (&[Access], &[usize]),
    ) -> Result<Option<SunPasses>, RenderError> {
        let Some(sun) = &self.shadow else {
            return Ok(None);
        };
        let layers_end = shadow::LAYERS + self.sun_outline_count * shadow::OUTLINE_EXTRA;
        // Every frame draws into the same maps and finds in them what the last one left.
        let maps = graph.resource(
            ResourceDescriptor::of_texture(sun.maps.array_view.texture()),
            ResourceScope::Persistent {
                owner: SUN_MAPS_OWNER,
                epoch: self.key.device_generation,
                initialized: true,
            },
        )?;
        // Every caster pass interpolates translations by the history
        // serials' presentation alpha.
        let serials = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: history_gpu::SERIAL_BYTES,
                usage: wgpu::BufferUsages::UNIFORM,
            },
            ResourceScope::Imported { initialized: true },
        )?;
        // Each pass's caster view: light matrix and upstream clip flag.
        // The near views share a depth attachment with the height map, but each
        // has its own caster matrix and (when enabled) culled list.
        let matrices = (0..layers_end + self.near_suns)
            .map(|_| {
                graph.resource(
                    ResourceDescriptor::Buffer {
                        bytes: shadow::CASTER_VIEW_RANGE,
                        usage: wgpu::BufferUsages::UNIFORM,
                    },
                    ResourceScope::Imported { initialized: true },
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let uniform = |resource: &ResourceId, bytes| {
            Access::new(resource.clone(), 0..bytes, AccessKind::UniformRead)
        };
        let near = &matrices[layers_end as usize..];
        // Culled camera modes on the bucket route: one compaction lists each
        // pass's casters against that pass's own view, which it reads.
        let count = self.sun_cascade_count;
        let layers = || {
            (0..count).chain(std::iter::once(
                crate::shader_constants::SHADOW_HEIGHT_LAYER,
            ))
        };
        let mut counted = Vec::new();
        let lists = match &self.caster_culling {
            Some(culling) => {
                let mut cull = vec![
                    Access::new(
                        instance.clone(),
                        0..self.instance_bytes,
                        AccessKind::StorageRead,
                    ),
                    uniform(&serials, history_gpu::SERIAL_BYTES),
                ];
                cull.extend(
                    layers()
                        .map(|index| uniform(&matrices[index as usize], shadow::CASTER_VIEW_RANGE)),
                );
                cull.extend(
                    near.iter()
                        .map(|view| uniform(view, shadow::CASTER_VIEW_RANGE)),
                );
                cull.extend(geometry.compaction().cloned());
                let ids = culling.append_outputs(graph, &mut cull)?;
                counted.extend(
                    self.counted_suns()
                        .iter()
                        .map(|sun| ids.lists[sun.list].1.clone()),
                );
                let key = self.caster_cull_key();
                prepared_keys.insert(key);
                graph.declare(
                    PassKey::CasterCull,
                    PassBody {
                        scope: PassScope::View(1),
                        pipeline: Some(key),
                        accesses: cull,
                        external_side_effect: false,
                    },
                );
                Some(
                    ids.lists
                        .iter()
                        .map(|list| culling.list_reads(list))
                        .collect::<Vec<_>>(),
                )
            }
            None => None,
        };
        for index in shadow::drawing_layers(count, self.sun_outline_count) {
            let (cascade, _) = shadow::layer_sample(index as usize, shadow::MAPS);
            let matrix = matrices[index as usize].clone();
            // Unculled casters read the route's member list; culled ones
            // read their own pass's list and records.
            let mut caster_reads: Vec<Access> = match &lists {
                Some(lists) => geometry
                    .mesh()
                    .iter()
                    .cloned()
                    .chain(lists[cascade].iter().cloned())
                    .collect(),
                None => geometry.direct().cloned().collect(),
            };
            if index as usize == shadow::HEIGHT_LAYER {
                for (list, view) in (shadow::MAPS..).zip(near) {
                    caster_reads.push(uniform(view, shadow::CASTER_VIEW_RANGE));
                    if let Some(lists) = &lists {
                        caster_reads.extend(lists[list].iter().cloned());
                    }
                }
            }
            let key = self.shadow_key(index);
            prepared_keys.insert(key);
            let draw = graph.declare(
                if index as usize == shadow::HEIGHT_LAYER {
                    PassKey::HorizonHeights
                } else {
                    PassKey::sun_cascade(index)
                },
                PassBody {
                    scope: PassScope::View(1),
                    pipeline: Some(key),
                    accesses: [
                        Access::new(
                            instance.clone(),
                            0..self.instance_bytes,
                            AccessKind::StorageRead,
                        ),
                        Access::new(
                            matrix,
                            0..shadow::CASTER_VIEW_RANGE,
                            AccessKind::UniformRead,
                        ),
                        Access::new(
                            serials.clone(),
                            0..history_gpu::SERIAL_BYTES,
                            AccessKind::UniformRead,
                        ),
                        Access::new(
                            maps.clone(),
                            u64::from(index)..u64::from(index + 1),
                            AccessKind::AttachmentLoad,
                        ),
                    ]
                    .into_iter()
                    .chain(caster_reads)
                    .chain(contribution_reads.iter().cloned())
                    .collect(),
                    external_side_effect: false,
                },
            );
            for &simulate in simulate_draws {
                graph.dependency(simulate, draw)?;
            }
        }
        let sample = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: shadow::SAMPLE_BYTES as u64,
                usage: wgpu::BufferUsages::UNIFORM,
            },
            ResourceScope::Imported { initialized: true },
        )?;
        Ok(Some(SunPasses {
            maps,
            counted,
            sample,
            cascades: count,
            outlines: self.sun_outline_count,
        }))
    }
}
