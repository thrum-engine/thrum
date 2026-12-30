//! Select the primary scene inputs shared by requested secondary views.
//! Slots own their local targets, light clusters, Sun maps and visibility lists.

use super::{
    PreparedSynthetic, SceneContext, SyntheticTargetInputs, SyntheticView,
    recording::PassRecording,
    secondary::{self, Resources, SecondaryPrepared, SecondarySet, Stage},
    shadow,
};
use crate::{
    error::RenderError,
    features::{
        entry::FeatureShadows,
        views::{SecondaryView, SecondaryViewError, SecondaryViewRequest, SecondaryViewSlot},
    },
    graph::{Access, AccessKind, CompiledPass, FrameGraph, PipelineKey, ResourceId},
};
use std::collections::BTreeSet;

#[cfg(not(target_arch = "wasm32"))]
impl SyntheticTargetInputs {
    pub(crate) fn resize_secondary(&mut self, extents: &[[u32; 2]]) -> SecondarySet {
        SecondarySet::resized(
            &mut self.secondary,
            extents,
            self.capabilities.device(),
            self.view_sample.camera_position(),
        )
    }
}

impl PreparedSynthetic {
    pub(crate) fn take_secondary(&mut self) -> SecondarySet {
        std::mem::take(&mut self.secondary)
    }

    pub(crate) fn restore_secondary(&mut self, set: SecondarySet) {
        self.secondary = set;
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn publish_secondary_extent(&mut self, set: SecondarySet) {
        self.secondary.replace_targets(set);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn secondary_extents(&self) -> impl Iterator<Item = [u32; 2]> + '_ {
        self.secondary
            .handles()
            .iter()
            .map(SecondaryView::maximum_extent)
    }

    pub(crate) fn secondary_view_count(&self) -> usize {
        self.secondary.slots().len()
    }
    /// Admit and prepare before a contribution sees its surface. No declaration
    /// takes the original preparation path and creates nothing for views.
    pub(crate) fn prepare_secondary_views(
        &mut self,
        queue: &wgpu::Queue,
        slots: &[SecondaryViewSlot],
        extent: [u32; 2],
        sources: &[super::SyntheticPointLight],
    ) -> Result<(), SecondaryViewError> {
        SecondaryViewSlot::validate(slots, extent, self.capabilities.limits())?;
        if !slots.is_empty()
            && self.shadow.is_some()
            && self.capabilities.limits().max_bindings_per_bind_group
                <= shadow::FILTER_SAMPLER_BINDING
        {
            return Err(SecondaryViewError::RecordLimit);
        }
        let [uniforms, textures] = secondary::shader_input_counts(
            self.shadow.is_some(),
            self.air_shadow.is_some(),
            self.forward_weather.mapped,
        );
        if !slots.is_empty()
            && self
                .capabilities
                .limits()
                .max_uniform_buffers_per_shader_stage
                < uniforms
        {
            return Err(SecondaryViewError::RecordLimit);
        }
        // Material arrays (4), atmosphere products (5), own cascades and the
        // shared height field (2), atmospheric Sun visibility (1), and cloud.
        if !slots.is_empty()
            && self
                .capabilities
                .limits()
                .max_sampled_textures_per_shader_stage
                < textures
        {
            return Err(SecondaryViewError::ShaderLimit);
        }
        let geometry = match self.bucket_route.as_ref() {
            Some(route)
                if self.visibility.is_some() && self.shadow.is_some() && !slots.is_empty() =>
            {
                Some(secondary::sun::CasterGeometry {
                    route,
                    meshes: self
                        .mesh_arena
                        .visibility_records()
                        .map_err(|_| SecondaryViewError::RecordLimit)?,
                    instances: self.instance_upload.buffer(),
                    serials: self.history.serial_buffer(),
                })
            }
            _ => None,
        };
        let prepared = slots
            .iter()
            .zip(0_u32..)
            .map(|(slot, index)| {
                self.prepare_secondary_slot(
                    queue,
                    index,
                    slot.extent(extent),
                    sources,
                    geometry.as_ref(),
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.secondary = SecondarySet::new(prepared, sources);
        Ok(())
    }
}

impl PreparedSynthetic {
    fn prepare_secondary_slot(
        &self,
        queue: &wgpu::Queue,
        index: u32,
        extent: [u32; 2],
        sources: &[super::SyntheticPointLight],
        geometry: Option<&secondary::sun::CasterGeometry<'_>>,
    ) -> Result<SecondaryPrepared, SecondaryViewError> {
        let device = self.capabilities.device();
        let variant = crate::shaders::SceneVariant {
            lighting: self.atmosphere.as_ref().map_or(
                crate::atmosphere::overlay::Lighting::Clear,
                crate::atmosphere::AtmospherePrepared::overlay_lighting,
            ),
            atmosphere: crate::shaders::AtmosphereVariant::new(
                self.atmosphere.is_some(),
                self.air_shadow.is_some(),
            ),
            cloud: self.forward_weather.cloud,
            charts: self.forward_weather.charts,
            wetness: self
                .wetness
                .as_ref()
                .map(crate::wetness::PreparedWetness::program),
            sun_path: self
                .sun_path
                .as_ref()
                .map(crate::sun_path::SunPathTarget::source),
            shadows: self.shadowed().into(),
            mapped_sun: crate::render_config::MappedSunFilter::for_secondary_view(
                self.capabilities().adapter().backend,
            ),
            sun: crate::capabilities::SunShadowMethod::Maps,
            lamps: None,
            soft_sun: false,
            occlusion: None,
            bounce: false,
            probes: false,
            translucent: self.translucent,
            reflections: false,
            laid: self.laid.is_some(),
            view_sheet: self.monitors.is_some(),
            rain: self
                .shadow
                .as_ref()
                .is_some_and(super::ShadowPrepared::has_rain),
        };
        let aerial = self
            .atmosphere
            .as_ref()
            .map(|world| world.secondary_aerial(device, queue));
        let lighting = secondary::lighting::Lighting::new(
            device,
            queue,
            sources,
            &self.view_sample,
            self.capabilities.limits().max_storage_buffer_binding_size,
            |heads, indices| {
                crate::synthetic::forward::LightBindings {
                    directional: &self.directional_buffer,
                    environment_light: &self.environment_light,
                    local: &self.local_light_buffer,
                    heads,
                    indices,
                    atmosphere: self.atmosphere.as_ref(),
                    cloud: self.cloud.as_ref(),
                    weather: self.forward_weather,
                    wetness: self.wetness.as_ref(),
                    sun_path: self.sun_path.as_ref(),
                    aerial: aerial
                        .as_ref()
                        .map(crate::atmosphere::SecondaryAerial::sampled),
                    probes: None,
                    reflections: None,
                }
                .bind(
                    device,
                    &self.map_light_layout,
                    &self.exposure.samples,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
            },
        )?;
        let sun = self
            .shadow
            .as_ref()
            .map(|world| secondary::sun::Sun::new(world, device, geometry, queue))
            .transpose()
            .map_err(|_| SecondaryViewError::RecordLimit)?;
        Ok(SecondaryPrepared::new(
            &secondary::RasterInputs {
                device,
                queue,
                camera: self.view_sample.camera_position(),
                key: self.key,
                variant,
                light_layout: &self.map_light_layout,
                material_layout: &self.surface.material_layout,
                instance_layout: self.pipeline.get_bind_group_layout(3),
                visibility: self.visibility.as_ref(),
                route: self.bucket_route.as_ref(),
                instances: self.instance_upload.buffer(),
                serials: self.history.serial_buffer(),
                air_shadow: self.air_shadow.is_some(),
            },
            index,
            extent,
            lighting,
            aerial,
            sun,
        ))
    }
}
impl SyntheticTargetInputs {
    pub(super) fn append_secondary_views(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        shared: &[Access],
    ) -> Result<(Vec<Resources>, Vec<Access>), RenderError> {
        let mut resources = Vec::with_capacity(self.secondary.len());
        let mut reads = Vec::with_capacity(self.secondary.len() * 3);
        for (index, slot) in self.secondary.iter().enumerate() {
            let (ids, mut inputs) =
                slot.append(graph, keys, shared, index, self.visibility.as_ref())?;
            resources.push(ids);
            reads.append(&mut inputs);
        }
        Ok((resources, reads))
    }

    pub(super) fn secondary_inputs(&self, accesses: &[Access], route: &[Access]) -> Vec<Access> {
        if self.secondary.is_empty() {
            return Vec::new();
        }
        let mut inputs = accesses.to_vec();
        if self.bucket_route.is_some() && self.visibility.is_some() {
            inputs.extend_from_slice(route);
        }
        inputs
    }

    pub(super) fn append_secondary_consumers(
        &self,
        graph: &mut FrameGraph,
        keys: &mut BTreeSet<PipelineKey>,
        mut shared: Vec<Access>,
        exposure: &ResourceId,
        opaque: &mut Vec<Access>,
        late: &mut Vec<Access>,
    ) -> Result<Vec<Resources>, RenderError> {
        if self.secondary.is_empty() {
            return Ok(Vec::new());
        }
        shared.push(Access::new(
            exposure.clone(),
            0..super::exposure::SAMPLE_BYTES,
            AccessKind::UniformRead,
        ));
        let (resources, reads) = self.append_secondary_views(graph, keys, &shared)?;
        opaque.extend_from_slice(&reads);
        late.extend(reads);
        Ok(resources)
    }
}

impl PreparedSynthetic {
    fn secondary_camera(&self, request: &SecondaryViewRequest) -> SyntheticView {
        SecondaryPrepared::camera(
            self.pending_view.as_ref().unwrap_or(&self.view_sample),
            request,
        )
    }

    pub(super) fn upload_secondary_views(&self) -> Result<secondary::UploadViews, RenderError> {
        secondary::upload_views(
            self.secondary
                .slots()
                .iter()
                .map(SecondaryPrepared::requested),
            self.shadow
                .as_ref()
                .map(shadow::ShadowPrepared::inputs)
                .as_ref(),
            |index, request| {
                let camera = self.secondary_camera(request);
                let record = self.secondary.slots()[index].upload(
                    request,
                    &camera,
                    f32::from_bits(self.exposure_bits),
                    self.view_id.audience(),
                );
                let casters = self
                    .shadow
                    .as_ref()
                    .map(|shadow| shadow.receiver_casters(camera.raster_projection()));
                (record, casters)
            },
        )
    }
}

impl SceneContext<'_> {
    pub(super) fn secondary_stage(
        &mut self,
        index: usize,
        stage: Stage,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let prepared = self.prepared;
        let slot = &prepared.secondary.slots()[index];
        let Some(request) = slot.requested() else {
            return Ok(());
        };
        match stage {
            Stage::Opaque => self.secondary(index, &request, compiled),
            Stage::Sun(layer) => self.secondary_sun(index, &request, layer as usize, compiled),
            Stage::Casters if request.cascades == 0 => Ok(()),
            Stage::Casters => {
                self.secondary_drawings(index, &request)?;
                let (culling, _) = slot
                    .caster_culling()
                    .ok_or(RenderError::GraphPassMismatch)?;
                culling
                    .encode_layers(
                        self.encoder,
                        self.generation,
                        compiled,
                        self.timings.as_deref_mut(),
                        0..request.cascades as usize,
                    )?
                    .then_some(())
                    .ok_or(RenderError::GraphPassMismatch)
            }
            Stage::Visibility => slot.visibility(
                prepared
                    .visibility
                    .as_ref()
                    .ok_or(RenderError::GraphPassMismatch)?,
                self.encoder,
                self.generation,
                compiled,
                self.timings.as_deref_mut(),
            ),
            Stage::Clusters => slot.clusters(
                &prepared.secondary_camera(&request),
                prepared.secondary.sources(),
                self.encoder,
                self.generation,
                compiled,
                self.timings.as_deref_mut(),
            ),
            Stage::Aerial => {
                let world = prepared
                    .atmosphere
                    .as_ref()
                    .ok_or(RenderError::GraphPassMismatch)?;
                slot.update_aerial(&request, &prepared.secondary_camera(&request), world)?
                    .encode(
                        self.encoder,
                        self.generation,
                        compiled,
                        self.timings.as_deref_mut(),
                    )
            }
        }
    }

    fn secondary_drawings(
        &mut self,
        index: usize,
        request: &SecondaryViewRequest,
    ) -> Result<&secondary::sun::Layers, RenderError> {
        let slot = &self.prepared.secondary.slots()[index];
        let sun = slot.shadow().ok_or(RenderError::GraphPassMismatch)?;
        let world = self
            .prepared
            .shadow
            .as_ref()
            .ok_or(RenderError::GraphPassMismatch)?;
        let bounds = self
            .contribution
            .as_deref()
            .and_then(FeatureShadows::shadow_bounds);
        secondary::sun::Drawings::for_slot(&mut self.secondary_sun, index, request, bounds, || {
            sun.write_secondary(
                world,
                &request.camera,
                (request.cascades, request.shadow_reach),
                bounds,
            )
        })
    }

    fn secondary_sun(
        &mut self,
        index: usize,
        request: &SecondaryViewRequest,
        layer: usize,
        pass: &CompiledPass,
    ) -> Result<(), RenderError> {
        let prepared = self.prepared;
        let slot = &prepared.secondary.slots()[index];
        let (cascade, sample) = shadow::layer_sample(layer, shadow::SECONDARY_CASCADES as usize);
        if cascade >= request.cascades as usize
            || (sample != 0
                && cascade
                    >= shadow::outline_count(request.cascades, request.shadow_reach) as usize)
        {
            return Ok(());
        }
        let sun = slot.shadow().ok_or(RenderError::GraphPassMismatch)?;
        let (matrix, patch) = self.secondary_drawings(index, request)?[layer];
        let arena = prepared
            .mesh_arena
            .buffers()
            .ok_or(RenderError::GraphPassMismatch)?;
        let (indices, base_vertex) = prepared.cube_draw.clone();
        let cube = [shadow::CasterDraw {
            bucket: 0,
            member_offset: 0,
            indices,
            base_vertex,
            instances: prepared.instance_upload.active_count(),
        }];
        let casters = shadow::CasterDraws {
            indices: &arena.indices,
            two_sided: prepared.instance_upload.two_sided_count() != 0,
            members: prepared.shadow_members.as_ref(),
            culled: match slot.caster_culling() {
                Some((culling, groups)) => Some((
                    &groups[cascade],
                    culling
                        .lists()
                        .nth(cascade)
                        .ok_or(RenderError::GraphPassMismatch)?
                        .1,
                )),
                None => None,
            },
            draws: prepared
                .bucket_route
                .as_ref()
                .map_or(&cube, super::BucketRoute::caster_draws),
        };
        let culled = casters.culled.is_some();
        let synthetic = casters
            .draws
            .iter()
            .any(|draw| shadow::caster_command(draw, culled).is_some());
        let contribution = self
            .contribution
            .as_deref()
            .filter(|entry| entry.secondary_views_enabled())
            .map(|entry| {
                let cascade = shadow::layer_volume(Some(index), layer, matrix);
                shadow::CasterContribution::Secondary(entry, index, cascade.within(patch.corners()))
            });
        let shadow_owners = self.timings.as_ref().map(|_| {
            let live_contrib = self
                .contribution
                .as_deref()
                .filter(|entry| entry.secondary_views_enabled())
                .map(|entry| entry.pass_owners(crate::timing::ContributedPass::SecondaryShadow));
            crate::timing::ContributionOwners::resolve_fused_live(
                crate::timing::FusedPassRole::SecondaryShadow,
                synthetic,
                false,
                live_contrib.as_ref(),
            )
        });
        let draw = shadow::LayerDraw {
            target: sun.maps(),
            index: layer,
            renewed: true,
            sheets: [
                Some(shadow::SheetDraw {
                    sheet: cascade,
                    patch,
                    casters,
                    contribution,
                }),
                None,
                None,
            ],
        };
        sun.encode_layer(
            self.encoder,
            prepared.history.read_group(),
            &draw,
            shadow::LayerPass {
                compiled: pass,
                resource: self.graph_ids.secondary[index].sun()?,
                generation: self.generation,
                timings: self
                    .timings
                    .as_deref_mut()
                    .map(|timings| (timings, shadow_owners.as_ref())),
            },
        )
        .map(|_| ())
    }
}

impl SceneContext<'_> {
    fn secondary(
        &mut self,
        index: usize,
        request: &SecondaryViewRequest,
        compiled: &CompiledPass,
    ) -> Result<(), RenderError> {
        let prepared = self.prepared;
        let slot = &prepared.secondary.slots()[index];
        slot.cpu_lights(
            &prepared.secondary_camera(request),
            prepared.secondary.sources(),
        )?;
        if slot.shadow().is_some() {
            self.secondary_drawings(index, request)?;
        }
        let ids = &self.graph_ids.secondary[index];
        let secondary_contrib = self
            .contribution
            .as_deref()
            .is_some_and(crate::features::entry::FeatureCameras::secondary_views_enabled);
        let owners = self.timings.as_ref().map(|_| {
            prepared.contribution_owners().resolve_fused(
                crate::timing::FusedPassRole::SecondaryOpaque,
                prepared.has_synthetic_geometry(),
                false,
                secondary_contrib,
            )
        });

        let mut pass = slot.begin(
            PassRecording::new(
                compiled,
                self.encoder,
                self.generation,
                self.timings.as_deref_mut(),
            ),
            ids,
            request.extent,
            self.exposure_side,
            owners.as_ref(),
        )?;
        pass.set_bind_group(2, &prepared.materials, &[]);
        pass.set_bind_group(3, prepared.history.read_group(), &[]);
        if let Some(route) = &prepared.bucket_route {
            route.draw_secondary(
                &mut pass,
                &self.target.secondary[index],
                &prepared.mesh_arena,
                slot.pipelines(),
                slot.indirect(),
                prepared
                    .row_materials
                    .as_ref()
                    .map(|rows| (rows, &prepared.materials)),
            )?;
        } else {
            pass.set_pipeline(
                &slot.pipelines()[if prepared.instance_upload.two_sided_count() == 0 {
                    0
                } else {
                    2
                }],
            );
            pass.set_bind_group(0, &self.target.secondary[index], &[0]);
            let buffers = prepared
                .mesh_arena
                .buffers()
                .ok_or(RenderError::GraphPassMismatch)?;
            pass.set_index_buffer(buffers.indices.slice(..), wgpu::IndexFormat::Uint32);
            if let Some(args) = slot.indirect() {
                pass.draw_indexed_indirect(args, 0);
            } else {
                for rows in prepared.instance_upload.draw_ranges() {
                    pass.draw_indexed(prepared.cube_draw.0.clone(), prepared.cube_draw.1, rows);
                }
            }
        }
        if let Some(contribution) = self
            .contribution
            .as_deref()
            .filter(|entry| entry.secondary_views_enabled())
        {
            let offsets: &[u32] = if prepared.bucket_route.is_some() {
                &[0, 0]
            } else {
                &[0]
            };
            pass.set_bind_group(0, &self.target.secondary[index], offsets);
            contribution.draw_secondary(index, &mut pass);
        }
        Ok(())
    }
}
