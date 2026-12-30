//! Choose the light resources that fit both views before allocating either.
use crate::abi::AbiError;
use crate::abi::light::{DIRECTIONAL_BYTES, ENVIRONMENT_BYTES};
use crate::atmosphere::ground_band;
use crate::binding;
use crate::capabilities::{LampShadowMethod, LightReduction};
use crate::records::{CloudField, ClusterHead, LocalSource};
use crate::synthetic::{
    RenderError, forward, lamp_shadows::LampShadows, probe_volume, raytrace, screen_occlusion,
    screen_reflection,
};

pub(super) fn admit_forward_textures(
    limits: &wgpu::Limits,
    base: u32,
    lighting: binding::StageBindings,
) -> Result<(), RenderError> {
    if limits.max_sampled_textures_per_shader_stage < base + lighting.sampled_textures {
        return Err(AbiError::DeviceLimits.into());
    }
    Ok(())
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "independent optional light resources"
)]
#[derive(Clone, Copy)]
pub(super) struct LightFeatures {
    pub(super) atmosphere: bool,
    pub(super) overlay: bool,
    pub(super) cloud: crate::shaders::CloudVariant,
    pub(super) sun_path: bool,
    pub(super) columns_only: bool,
    pub(super) view_sheet: bool,
    pub(super) wetness: bool,
    pub(super) trace_lights: bool,
    pub(super) ambient_enabled: bool,
    pub(super) soft_sun: bool,
    pub(super) lamp_shadows: Option<LampShadowMethod>,
    /// The bounce's bindings; `Some(true)` when its frame is bound apart.
    pub(super) bounce: Option<bool>,
    /// LIGHTING's probe volume read bindings (slots 35..=37).
    pub(super) probes: bool,
    /// LIGHTING's screen-space reflection bindings (slots 40..=43).
    pub(super) reflections: bool,
}

impl LightFeatures {
    /// The order is part of the look. Repack buffers before losing any image.
    pub(super) fn give_way(&mut self) -> Option<LightReduction> {
        use LightReduction as Loss;
        if self.bounce.take().is_some() {
            Some(Loss::Bounce)
        } else if std::mem::take(&mut self.reflections) {
            Some(Loss::Reflections)
        } else if self.cloud.ground() {
            self.cloud = self.cloud.without_ground();
            Some(Loss::GroundBand)
        } else if std::mem::take(&mut self.ambient_enabled) {
            Some(Loss::AmbientOcclusion)
        } else if self.sun_path && !self.columns_only {
            self.columns_only = true;
            Some(Loss::Caustics)
        } else {
            std::mem::take(&mut self.probes).then_some(Loss::Probes)
        }
    }
}

/// Both views use the same fitted features and the same binding order.
/// Only the primary view may use the entries beyond the shared prefix.
pub(super) struct LightPlan {
    features: LightFeatures,
    weather: forward::Weather,
    entries: Vec<wgpu::BindGroupLayoutEntry>,
    mapped: usize,
    reductions: Vec<LightReduction>,
}

impl LightPlan {
    pub(super) fn features(&self) -> LightFeatures {
        self.features
    }

    pub(super) fn weather(&self) -> forward::Weather {
        self.weather
    }

    pub(super) fn primary(&self) -> &[wgpu::BindGroupLayoutEntry] {
        &self.entries
    }

    pub(super) fn secondary(&self) -> &[wgpu::BindGroupLayoutEntry] {
        &self.entries[..self.mapped]
    }

    pub(super) fn extended(&self) -> bool {
        self.entries.len() > self.mapped
    }

    pub(super) fn into_reductions(self) -> Vec<LightReduction> {
        self.reductions
    }
}

/// Admit one layout for the main camera and the mapped secondary view.
/// Only a capacity refusal can trade away another resource.
pub(super) fn fit_lights(
    limits: &wgpu::Limits,
    shadows: bool,
    air_shadow: bool,
    mut features: LightFeatures,
) -> Result<LightPlan, RenderError> {
    let mut reductions = Vec::new();
    loop {
        match forward_layout(limits, shadows, air_shadow, features) {
            Ok((weather, entries, mapped)) => {
                return Ok(LightPlan {
                    features,
                    weather,
                    entries,
                    mapped,
                    reductions,
                });
            }
            Err(error @ RenderError::Abi(AbiError::DeviceLimits)) => {
                reductions.push(features.give_way().ok_or(error)?);
            }
            Err(error) => return Err(error),
        }
    }
}

// Four material arrays and the two shadow fields are shared with cooked
// forward draws. The secondary view trades the AO input for a height map.
// Count the actual light group so adding an effect also updates admission.
fn forward_layout(
    limits: &wgpu::Limits,
    shadows: bool,
    air_shadow: bool,
    features: LightFeatures,
) -> Result<(forward::Weather, Vec<wgpu::BindGroupLayoutEntry>, usize), RenderError> {
    use crate::atmosphere::overlay::{ChartBindings, LENT};
    let mut charts = ChartBindings::for_ground(features.cloud.ground());
    let (mut entries, mut mapped) = light_layout_entries(features, charts);
    let count = |entries: &[wgpu::BindGroupLayoutEntry]| {
        binding::StageBindings::count([entries], wgpu::ShaderStages::FRAGMENT)
    };
    let textures = |entries: &[wgpu::BindGroupLayoutEntry], mapped: usize| {
        let shared =
            4 + u32::from(features.view_sheet) + u32::from(shadows) * (1 + u32::from(air_shadow));
        admit_forward_textures(limits, shared, count(entries))?;
        admit_forward_textures(
            limits,
            shared + u32::from(shadows),
            count(&entries[..mapped]),
        )
    };
    textures(&entries, mapped)?;
    // WebGPU gives a stage twelve uniform buffers, and one more leaves the whole page black. The view
    // and auxiliary records, the shadow and the lights take most of them. A draw brings one: a ground's
    // frame, a cooked material's clock or a crown's table. Leave a second uniform free when that
    // costs no part of the picture. A mirror has a clip record too. Material records use storage.
    let mut fits = || {
        [2, 1].into_iter().any(|spare| {
            let ways = [ChartBindings::Uniform, ChartBindings::Storage].into_iter();
            let ways = ways.chain((1..=LENT.len()).map(ChartBindings::Lent));
            // Weather near the ground always reads the charts from storage.
            ways.skip(usize::from(features.cloud.ground())).any(|way| {
                charts = way;
                (entries, mapped) = light_layout_entries(features, way);
                if entries
                    .iter()
                    .any(|entry| entry.binding >= limits.max_bindings_per_bind_group)
                {
                    return false;
                }
                let (all, mirror) = (count(&entries), count(&entries[..mapped]));
                let uniforms = all.uniform_buffers.max(mirror.uniform_buffers + 1);
                2 + u32::from(shadows) + spare + uniforms
                    <= limits.max_uniform_buffers_per_shader_stage
                    && all.storage_buffers < limits.max_storage_buffers_per_shader_stage
                    && all.samplers + 1 + u32::from(shadows) <= limits.max_samplers_per_shader_stage
                    && all.storage_textures <= limits.max_storage_textures_per_shader_stage
            })
        })
    };
    if !fits() {
        return Err(AbiError::DeviceLimits.into());
    }
    Ok((
        forward::Weather {
            cloud: features.cloud,
            charts,
            mapped: count(&entries[..mapped]),
        },
        entries,
        mapped,
    ))
}

// Secondary views use the mapped prefix. Primary views may append traced effects.
pub(super) fn light_layout_entries(
    LightFeatures {
        atmosphere,
        overlay,
        cloud,
        sun_path,
        columns_only,
        view_sheet: _,
        wetness,
        trace_lights,
        ambient_enabled,
        soft_sun,
        lamp_shadows,
        bounce,
        probes,
        reflections,
    }: LightFeatures,
    charts: crate::atmosphere::overlay::ChartBindings,
) -> (Vec<wgpu::BindGroupLayoutEntry>, usize) {
    use crate::light_group as slots;
    let mut light_entries = vec![
        binding::uniform(
            slots::LIGHT,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            DIRECTIONAL_BYTES,
        ),
        binding::storage(
            slots::LOCAL_LIGHTS,
            wgpu::ShaderStages::FRAGMENT,
            true,
            size_of::<LocalSource>() as u64,
        ),
        binding::storage(
            slots::CLUSTER_HEADS,
            wgpu::ShaderStages::FRAGMENT,
            true,
            size_of::<ClusterHead>() as u64,
        ),
        binding::storage(
            slots::CLUSTER_INDICES,
            wgpu::ShaderStages::FRAGMENT,
            true,
            size_of::<u32>() as u64,
        ),
        binding::uniform(
            slots::ENVIRONMENT_LIGHT,
            wgpu::ShaderStages::VERTEX_FRAGMENT,
            ENVIRONMENT_BYTES,
        ),
    ];
    if atmosphere {
        if overlay {
            light_entries.extend(charts.layout(wgpu::ShaderStages::FRAGMENT));
        }
        for (binding, dimension) in [
            (slots::AERIAL_SCATTER, wgpu::TextureViewDimension::D2Array),
            (
                slots::AERIAL_TRANSMITTANCE,
                wgpu::TextureViewDimension::D2Array,
            ),
            (slots::SKY_REFLECTION, wgpu::TextureViewDimension::Cube),
            (slots::SKY_DFG, wgpu::TextureViewDimension::D2),
            (slots::SURFACE_TRANSMITTANCE, wgpu::TextureViewDimension::D2),
        ] {
            light_entries.push(binding::texture(
                binding,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::TextureSampleType::Float { filterable: true },
                dimension,
            ));
        }
        for binding in [slots::AERIAL_SAMPLER, slots::SKY_REFLECTION_SAMPLER] {
            light_entries.push(binding::sampler(
                binding,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::SamplerBindingType::Filtering,
            ));
        }
        light_entries.push(binding::uniform(
            slots::AERIAL_FRAME,
            wgpu::ShaderStages::FRAGMENT,
            crate::records::ATMOSPHERE_BYTES,
        ));
    }
    light_entries.push(binding::uniform(
        slots::SCENE_EXPOSURE,
        wgpu::ShaderStages::FRAGMENT,
        size_of::<[f32; 4]>() as u64,
    ));
    if cloud.present() {
        light_entries.push(binding::texture(
            slots::CLOUD_OPTICAL_DEPTH,
            wgpu::ShaderStages::FRAGMENT,
            wgpu::TextureSampleType::Float { filterable: true },
            wgpu::TextureViewDimension::D2,
        ));
        light_entries.push(binding::uniform(
            slots::CLOUD_FIELD,
            wgpu::ShaderStages::FRAGMENT,
            if cloud.gpu() {
                size_of::<crate::atmosphere::GpuSunMapping>() as u64
            } else {
                size_of::<CloudField>() as u64
            },
        ));
    }
    if cloud.ground() {
        light_entries.extend(ground_band::GroundBandPrepared::layout(
            wgpu::ShaderStages::FRAGMENT,
        ));
    }
    if sun_path {
        light_entries.extend(crate::sun_path::SunPathTarget::layouts(!columns_only));
    }
    if wetness {
        light_entries.push(crate::wetness::PreparedWetness::forward_layout());
    }
    let mapped = light_entries.len();
    if trace_lights {
        light_entries.push(binding::acceleration_structure(
            slots::SCENE_STRUCTURE,
            wgpu::ShaderStages::FRAGMENT,
        ));
    }
    if ambient_enabled {
        light_entries.extend(raytrace::ambient::Ambient::light_entries());
    }
    if soft_sun {
        light_entries.extend(raytrace::soft::SoftPipelines::light_entries());
    }
    if let Some(method) = lamp_shadows {
        light_entries.extend(LampShadows::layout_entries(method));
    }
    if let Some(frame) = bounce {
        light_entries.extend(screen_occlusion::bounce_light_entries(frame));
    }
    if probes {
        light_entries.extend(probe_volume::forward_layout_entries());
    }
    if reflections {
        light_entries.extend(screen_reflection::light_layout_entries());
    }
    charts.lend(&mut light_entries);
    (light_entries, mapped)
}
