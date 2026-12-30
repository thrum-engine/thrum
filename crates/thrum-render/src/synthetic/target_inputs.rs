//! Retained inputs for allocating another target ring on the same device.

use super::{
    air_shadow::AirShadowPrepared, camera_culling::stats::CountedSun, display::SdrToneStage,
    mesh_arena, mesh_route, secondary, shadow, stars::StarPrepared, taau, temporal,
    view::SyntheticView,
};
use crate::{
    abi::TextureClasses,
    atmosphere::{AtmospherePrepared, CloudPrepared},
    capabilities::{DeviceContext, LampShadowMethod, culling::CullMode},
    error::RenderError,
    features::{effect::declaration::EffectGraph, frame::ContributionPasses},
    graph::PipelineKey,
    pass_key::PipelineRole,
    visibility::{VisibilityPrepared, casters::CasterCulling},
};
use std::sync::Arc;

/// Device resources retain their original handles. Only extent-dependent
/// attachments, bindings and providers are allocated by a target build.
#[expect(
    clippy::struct_excessive_bools,
    reason = "independent scene features are copied from the active renderer"
)]
pub(crate) struct SyntheticTargetInputs {
    pub(crate) view_id: crate::history::RenderViewId,
    pub(super) capabilities: DeviceContext,
    pub(super) key: PipelineKey,
    pub(super) owner: Arc<()>,
    pub(super) native: Option<Arc<dyn crate::resources::native::NativeProvider>>,
    pub(super) temporal_inputs: bool,
    pub(super) temporal: temporal::TemporalInputs,
    pub(super) taau: Option<taau::Taau>,
    pub(super) cloud: Option<CloudPrepared>,
    pub(super) sun_path: bool,
    pub(super) classes: TextureClasses,
    pub(super) view_sheet: bool,
    pub(super) row_base_colour_slots: usize,
    pub(super) mesh_buffers: mesh_arena::ArenaBuffers,
    pub(super) ray_demand: bool,
    pub(super) ray_structure: bool,
    pub(super) ray_tree: bool,
    pub(super) ray_hit_radiance: bool,
    pub(super) probe_volume: bool,
    pub(super) traced_view: bool,
    pub(super) traced_reflection_view: bool,
    pub(super) uses_shadow_rays: bool,
    pub(super) lamp_maps: Option<LampShadowMethod>,
    pub(super) screen_occlusion: Option<super::screen_occlusion::Pipelines>,
    pub(super) bloom: Option<super::camera_bloom::BloomPipelines>,
    pub(super) eye: Option<super::camera_eye::EyePipelines>,
    pub(super) screen_reflection: Option<super::screen_reflection::Pipelines>,
    pub(super) ambient: Option<super::raytrace::ambient::Pipelines>,
    pub(super) soft_sun: Option<super::raytrace::soft::SoftPipelines>,
    pub(super) bucket_route: Option<mesh_route::TargetMembers>,
    pub(super) caster_culling: Option<CasterCulling>,
    pub(super) display: SdrToneStage,
    pub(super) interface_inputs: Option<crate::sprite::interface::SpriteInputs>,
    pub(super) view_layout: wgpu::BindGroupLayout,
    pub(super) view_buffer: wgpu::Buffer,
    pub(super) view_sample: SyntheticView,
    pub(super) pending_view: Option<SyntheticView>,
    pub(super) frame_revision: u64,
    pub(super) directional_buffer: wgpu::Buffer,
    pub(super) environment_light: wgpu::Buffer,
    pub(super) cluster_bounds_bytes: Option<u64>,
    pub(super) exposure_samples: [wgpu::Buffer; 2],
    pub(super) instance_buffer: wgpu::Buffer,
    pub(super) history_serials: wgpu::Buffer,
    pub(super) material_bytes: u64,
    pub(super) instance_bytes: u64,
    pub(super) instance_count: u32,
    pub(super) local_light_bytes: u64,
    pub(super) cluster_head_bytes: u64,
    pub(super) cluster_index_bytes: u64,
    pub(super) shadow: Option<TargetSun>,
    pub(super) sun_cascade_count: u32,
    pub(super) sun_outline_count: u32,
    /// The near views beside the height map: under water, and what stands in the rain.
    pub(super) near_suns: u32,
    pub(super) air_shadow: Option<AirShadowPrepared>,
    pub(super) atmosphere: Option<AtmospherePrepared>,
    pub(super) contribution_passes: ContributionPasses,
    pub(crate) effect_graph: EffectGraph,
    pub(super) visibility: Option<VisibilityPrepared>,
    pub(super) stars: Option<StarPrepared>,
    pub(super) secondary: Vec<secondary::SecondaryPrepared>,
    pub(super) surfaces: Option<super::surfaces::Lighting>,
    pub(super) marks: Option<super::marks::Prepared>,
}

/// What a frame target binds to look the Sun's shadow up.
pub(super) struct TargetSun {
    pub(super) samples: wgpu::Buffer,
    filter_sampler: wgpu::Sampler,
    pub(super) maps: shadow::ShadowTarget,
}

impl TargetSun {
    pub(super) fn from_shadow(shadow: &shadow::ShadowPrepared) -> Self {
        Self {
            samples: shadow.sample_buffer.clone(),
            filter_sampler: shadow.filter_sampler.clone(),
            maps: shadow.maps().clone(),
        }
    }

    pub(super) fn bindings(&self) -> super::forward::bindings::Sun<'_> {
        super::forward::bindings::Sun {
            samples: &self.samples,
            maps: &self.maps.array_view,
            filter_sampler: &self.filter_sampler,
        }
    }
}

impl SyntheticTargetInputs {
    /// Rebuild pictures that are always drawn at their output's size.
    pub(crate) fn always_whole(&mut self) {
        if let Some(provider) = self
            .native
            .as_ref()
            .and_then(|native| native.for_whole_pictures())
        {
            self.native = Some(provider);
        }
    }
}

impl SyntheticTargetInputs {
    /// The caster lists whose counts are read back: every cascade's, and the height map's.
    pub(super) fn counted_suns(&self) -> Vec<CountedSun> {
        if self.caster_culling.is_none() || self.visibility.is_none() {
            return Vec::new();
        }
        let outlined = |cascade: u32| cascade < self.sun_outline_count;
        (0..self.sun_cascade_count)
            .map(|cascade| CountedSun {
                list: cascade as usize,
                layers: if outlined(cascade) {
                    crate::shader_constants::SUN_OUTLINE_SAMPLES
                } else {
                    1
                },
            })
            .chain(std::iter::once(CountedSun {
                list: shadow::HEIGHT_LAYER,
                layers: 1,
            }))
            .collect()
    }

    pub(super) fn camera_culling(&self) -> CullMode {
        self.visibility
            .as_ref()
            .map_or(CullMode::Direct, VisibilityPrepared::mode)
    }
}

impl SyntheticTargetInputs {
    pub(super) fn exposure_key(&self) -> PipelineKey {
        PipelineRole::Exposure.key(self.key)
    }

    pub(super) fn display_key(&self) -> PipelineKey {
        PipelineRole::Display.key(self.key)
    }
    /// A Sun cascade or the horizon height map.
    pub(super) fn shadow_key(&self, index: u32) -> PipelineKey {
        match index {
            0 => PipelineRole::ShadowNear,
            1 => PipelineRole::ShadowFar,
            index if index as usize == shadow::HEIGHT_LAYER => PipelineRole::HorizonHeights,
            index => PipelineRole::SunCascade(index),
        }
        .key(self.key)
    }
    /// The Sun caster cull, on the bucket route in culled camera modes.
    pub(super) fn caster_cull_key(&self) -> PipelineKey {
        PipelineRole::CasterCull.key(self.key)
    }
    pub(super) fn air_shadow_key(&self) -> PipelineKey {
        PipelineRole::AirShadow.key(self.key)
    }
    pub(super) fn cluster_key(&self) -> PipelineKey {
        PipelineRole::Cluster.key(self.key)
    }
    pub(super) fn history_key(&self) -> PipelineKey {
        PipelineRole::History.key(self.key)
    }
}
impl SyntheticTargetInputs {
    pub(super) fn validate_target_extent(
        &self,
        [width, height]: [u32; 2],
    ) -> Result<(), RenderError> {
        let limits = self.capabilities.limits();
        if width == 0
            || height == 0
            || width > limits.max_texture_dimension_2d
            || height > limits.max_texture_dimension_2d
            || (self.shadow.is_some() && shadow::SIZE > limits.max_texture_dimension_2d)
        {
            return Err(RenderError::TargetExtent);
        }
        Ok(())
    }
}
