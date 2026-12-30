//! Independent cascade targets and fits, with the world's height layer read
//! through a separate binding. No camera-visible list supplies these draws.
use crate::error::RenderError;
use crate::graph::{
    Access, AccessKind, FrameGraph, PassBody, PassScope, PipelineKey, ResourceDescriptor,
    ResourceId, ResourceScope,
};
use crate::pass_key::{PassKey, PipelineRole, SecondaryStage};
use crate::synthetic::{history_gpu, mesh_route::BucketRoute, shadow};
use crate::visibility::casters::{CasterCulling, CasterInputs};
use std::collections::BTreeSet;

pub(super) const PASS: &str = "secondary view Sun cascade";
const CULL_PASS: &str = "secondary view Sun caster cull";
#[derive(Clone)]
pub(in crate::synthetic) struct Sun {
    pub(super) prepared: shadow::ShadowPrepared,
    texture: wgpu::Texture,
    pub(super) culling: Option<(CasterCulling, Vec<wgpu::BindGroup>)>,
}

/// Only bucketed, culled geometry needs private caster lists.
/// Each slot reuses the same immutable mesh records while its lists are built.
pub(in crate::synthetic) struct CasterGeometry<'a> {
    pub(in crate::synthetic) route: &'a BucketRoute,
    pub(in crate::synthetic) meshes: Vec<crate::visibility::MeshRecord>,
    pub(in crate::synthetic) instances: &'a wgpu::Buffer,
    pub(in crate::synthetic) serials: &'a wgpu::Buffer,
}

impl Sun {
    pub(in crate::synthetic) fn new(
        world: &shadow::ShadowPrepared,
        device: &crate::device::PipelineDevice,
        geometry: Option<&CasterGeometry<'_>>,
        queue: &wgpu::Queue,
    ) -> Result<Self, RenderError> {
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(PASS),
            size: wgpu::Extent3d {
                width: shadow::SIZE,
                height: shadow::SIZE,
                depth_or_array_layers: shadow::SECONDARY_LAYERS,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: world.store().format(),
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let prepared = world.secondary(device, shadow::ShadowTarget::new(&texture));
        let culling = match geometry {
            Some(geometry) => {
                let route = geometry.route;
                let mut culling = CasterCulling::new(
                    device,
                    queue,
                    &geometry.meshes,
                    route.shape()?,
                    &CasterInputs {
                        instances: geometry.instances,
                        serials: geometry.serials,
                        members: route.member_inputs(),
                        views: prepared
                            .caster_views()
                            .into_iter()
                            .take(shadow::SECONDARY_CASCADES as usize)
                            .collect(),
                    },
                );
                culling.set_member_counts(route.counts());
                let groups = culling
                    .lists()
                    .map(|(list, _)| {
                        device.create_bind_group(&wgpu::BindGroupDescriptor {
                            label: Some(CULL_PASS),
                            layout: prepared.member_layout().expect("bucket caster layout"),
                            entries: &[wgpu::BindGroupEntry {
                                binding: 0,
                                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                                    buffer: list,
                                    offset: 0,
                                    size: wgpu::BufferSize::new(culling.segment_bytes()),
                                }),
                            }],
                        })
                    })
                    .collect();
                Some((culling, groups))
            }
            None => None,
        };
        Ok(Self {
            prepared,
            texture,
            culling,
        })
    }

    pub(super) fn append(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        key: PipelineKey,
        index: usize,
        shared: &[Access],
        opaque: &mut Vec<Access>,
    ) -> Result<ResourceId, RenderError> {
        let imported = ResourceScope::Imported { initialized: true };
        let maps = graph.resource(ResourceDescriptor::of_texture(&self.texture), imported)?;
        let matrices = (0..shadow::SECONDARY_LAYERS)
            .map(|_| {
                graph.resource(
                    ResourceDescriptor::Buffer {
                        bytes: shadow::CASTER_VIEW_RANGE,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    },
                    imported,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        let lists = if let Some((culling, _)) = &self.culling {
            let mut accesses = shared.to_vec();
            accesses.extend(
                matrices
                    .iter()
                    .take(shadow::SECONDARY_CASCADES as usize)
                    .map(|matrix| {
                        Access::new(
                            matrix.clone(),
                            0..shadow::CASTER_VIEW_RANGE,
                            AccessKind::UniformRead,
                        )
                    }),
            );
            let serials = graph.resource(
                ResourceDescriptor::Buffer {
                    bytes: history_gpu::SERIAL_BYTES,
                    usage: wgpu::BufferUsages::UNIFORM,
                },
                imported,
            )?;
            accesses.push(Access::new(
                serials,
                0..history_gpu::SERIAL_BYTES,
                AccessKind::UniformRead,
            ));
            culling.append_mesh_read(graph, &mut accesses)?;
            let ids = culling.append_outputs(graph, &mut accesses)?;
            let cull_key = PipelineRole::Secondary {
                view: crate::pass_key::pass_index(index),
                stage: SecondaryStage::Casters,
            }
            .key(key);
            keys.insert(cull_key);
            graph.declare(
                PassKey::Secondary {
                    view: crate::pass_key::pass_index(index),
                    stage: SecondaryStage::Casters,
                },
                PassBody {
                    scope: PassScope::View(index as u64 + 2),
                    pipeline: Some(cull_key),
                    accesses,
                    external_side_effect: false,
                },
            );
            Some(ids)
        } else {
            None
        };
        for (layer, matrix) in (0..shadow::SECONDARY_LAYERS).zip(matrices) {
            let (cascade, _) =
                shadow::layer_sample(layer as usize, shadow::SECONDARY_CASCADES as usize);
            let stage = SecondaryStage::Sun(layer);
            let key = PipelineRole::Secondary {
                view: crate::pass_key::pass_index(index),
                stage,
            }
            .key(key);
            keys.insert(key);
            let mut accesses = shared.to_vec();
            if let Some(ids) = &lists {
                let (culling, _) = self.culling.as_ref().expect("declared cull lists");
                accesses.extend(culling.list_reads(&ids.lists[cascade]));
            }
            accesses.extend([
                Access::new(
                    matrix,
                    0..shadow::CASTER_VIEW_RANGE,
                    AccessKind::UniformRead,
                ),
                Access::new(
                    maps.clone(),
                    u64::from(layer)..u64::from(layer + 1),
                    AccessKind::AttachmentClear,
                ),
            ]);
            graph.declare(
                PassKey::Secondary {
                    view: crate::pass_key::pass_index(index),
                    stage,
                },
                PassBody {
                    scope: PassScope::View(index as u64 + 2),
                    pipeline: Some(key),
                    accesses,
                    external_side_effect: false,
                },
            );
        }
        let samples = graph.resource(
            ResourceDescriptor::Buffer {
                bytes: shadow::SAMPLE_BYTES as u64,
                usage: self.prepared.sample_buffer.usage(),
            },
            imported,
        )?;
        opaque.extend([
            Access::new(
                maps.clone(),
                0..u64::from(shadow::SECONDARY_LAYERS),
                AccessKind::SampledRead,
            ),
            Access::new(
                samples,
                0..shadow::SAMPLE_BYTES as u64,
                AccessKind::UniformRead,
            ),
        ]);
        Ok(maps)
    }
}

pub(in crate::synthetic) type Layers =
    [(glam::Mat4, shadow::kept::Patch); shadow::SECONDARY_LAYERS as usize];

/// The caster pass, every active layer and the opaque reader need the
/// same fit. Keep it only for the current slot in this recording.
pub(in crate::synthetic) struct Drawings {
    index: usize,
    request: crate::features::views::SecondaryViewRequest,
    bounds: Option<[[f32; 3]; 2]>,
    layers: Layers,
}

impl Drawings {
    pub(in crate::synthetic) fn for_slot<'a>(
        current: &'a mut Option<Self>,
        index: usize,
        request: &crate::features::views::SecondaryViewRequest,
        bounds: Option<crate::features::shadow::bounds::ShadowBounds>,
        upload: impl FnOnce() -> Result<Layers, RenderError>,
    ) -> Result<&'a Layers, RenderError> {
        let corners = bounds.map(crate::features::shadow::bounds::ShadowBounds::corners);
        if current.as_ref().is_none_or(|old| {
            old.index != index || old.request != *request || old.bounds != corners
        }) {
            *current = Some(Self {
                index,
                request: *request,
                bounds: corners,
                layers: upload()?,
            });
        }
        Ok(&current.as_ref().expect("prepared slot").layers)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::features::{
        shadow::bounds::ShadowBounds,
        views::{SecondaryViewRequest, ViewAir},
    };
    use crate::synthetic::SyntheticView;
    use std::cell::Cell;

    #[test]
    fn only_a_matching_slot_in_this_recording_reuses_an_uploaded_fit() {
        let camera = SyntheticView::perspective(
            [0.0, 6.0, 0.0],
            [0.0, 0.0, -1.0],
            [0.0, 1.0, 0.0],
            0.8,
            1.0,
            0.1,
            100.0,
        )
        .unwrap();
        let request = SecondaryViewRequest::new(&camera, [64; 2], None, ViewAir::Camera).unwrap();
        let mut changed = request;
        changed.cascades = 2;
        let bounds = ShadowBounds::new([0.0; 3], [1.0; 3]);
        let calls = Cell::new(0);
        let fit = || {
            calls.set(calls.get() + 1);
            Ok([(glam::Mat4::IDENTITY, shadow::kept::Patch::WHOLE);
                shadow::SECONDARY_LAYERS as usize])
        };
        let mut recording = None;
        for _ in 0..4 {
            Drawings::for_slot(&mut recording, 0, &request, None, fit).unwrap();
        }
        assert_eq!(calls.get(), 1);
        Drawings::for_slot(&mut recording, 1, &request, None, fit).unwrap();
        Drawings::for_slot(&mut recording, 1, &changed, None, fit).unwrap();
        Drawings::for_slot(&mut recording, 1, &changed, bounds, fit).unwrap();
        assert_eq!(calls.get(), 4);
        let rejected = Drawings::for_slot(&mut recording, 1, &request, bounds, || {
            Err(RenderError::GraphPassMismatch)
        });
        assert!(rejected.is_err());
        Drawings::for_slot(&mut recording, 1, &request, bounds, fit).unwrap();
        assert_eq!(calls.get(), 5);
        Drawings::for_slot(&mut None, 1, &request, bounds, fit).unwrap();
        assert_eq!(calls.get(), 6);
    }
}
