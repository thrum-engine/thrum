//! On-demand read-only bindings for independent scene contributions.

use super::{gpu::AtmospherePrepared, overlay::ChartBindings};
use crate::binding;
use crate::shaders::wgsl;

/// The program and its resources are selected together. An alternate
/// group changes declarations only, including borrowed cloud records.
#[derive(Clone, Copy, Debug)]
struct ProductProgram {
    reflection: bool,
    far_aerial: bool,
    grid: Option<super::gpu::view_volume::DepthGrid>,
    lighting: super::overlay::Lighting,
    charts: ChartBindings,
    surface_sky: bool,
    cloud: Option<crate::render_config::CloudVariant>,
}

/// Read-only atmosphere products, created on the contribution's request.
///
/// The WGSL uses group 0. A consumer appends its entry points and binds `group`
/// against `layout`. All returned light is un-pre-exposed scene-linear Rec.709.
/// The lighting operations include `sun_irradiance(world_point)` in RGB lux,
/// `environment_sky_radiance(direction)` in RGB radiance,
/// `environment_diffuse(normal)` in RGB lux, `environment_aerial(world_point, uv)`
/// returning dimensionless transmission and RGB in-scatter, and
/// `environment_reflection(direction, roughness, view_cosine)` returning filtered
/// RGB radiance and the dimensionless split-sum pair.
/// For a surface receiver, `environment_sky_radiance(direction)` uses the
/// overlay's directional reflection product when available. The clear
/// chart remains available as `environment_clear_sky_radiance(direction)`.
/// `environment_sun_direction()` returns the same direction toward the Sun
/// that the forward shader reads from the scene's directional record.
///
/// Sky, diffuse and reflection belong to the active camera. Aerial starts at
/// that camera, with top-left normalized screen coordinates. Without a cloud
/// provider it clamps to 32 km. With one, sky-ending rays extend to the air's
/// boundary using chart-ratio transmission and optical-depth-apportioned sky
/// in-scatter. Points at 32 km and nearer retain the finite-volume arithmetic.
/// For a known ground hit, `environment_aerial_volume(world_point, uv)`
/// always stops at the last finite slice, including when a planar surface
/// extends above the atmosphere's curved horizon.
/// Reflection clamps roughness to 0.045–1 and view cosine to 0–1. Night support
/// is 0–15 km camera altitude, with the existing Sun-only fallback outside it.
/// Sun light supports arbitrary world points, clamps below the first 6.15 m
/// chart row, and is exactly zero behind the local planet horizon.
///
/// Call `environment_storage_scale()` and multiply the finished scene colour
/// once when writing the scene target. The lighting operations never apply it.
/// Resources remain owned by the atmosphere and must be rebuilt on replacement.
/// No chart dimensions, storage gains or mip choice belong to the consumer.
#[derive(Debug)]
pub struct EnvironmentProducts {
    /// Read-only group 0 layout for this library.
    pub layout: wgpu::BindGroupLayout,
    /// WGSL library to prepend to the consumer's own entry points.
    pub shader_source: String,
    program: ProductProgram,
    groups: [wgpu::BindGroup; 2],
    exposure: [wgpu::Buffer; 2],
    entries: Vec<wgpu::BindGroupLayoutEntry>,
    ground_band: Option<GroundBand>,
}

impl EnvironmentProducts {
    pub(crate) fn selection<'a>(
        &self,
        cloud: Option<&'a super::CloudPrepared>,
    ) -> ProductSelection<'a> {
        ProductSelection {
            far_aerial: self.program.far_aerial,
            cloud: cloud.filter(|_| self.program.cloud.is_some()),
            reflection: self.program.reflection,
            surface_sky: self.program.surface_sky,
            ground_band: self.ground_band.unwrap_or(GroundBand::Omitted),
            charts: self.program.charts,
        }
    }
    /// The library for a pipeline that binds [`Self::layout`] as another group than 0.
    #[must_use]
    pub fn shader_source_in(&self, group: u32) -> String {
        self.program.source(group)
    }

    /// Resolved exposure uniforms, in the same side order as the environment groups.
    /// A pre-tone diagnostic can bind the first four floats to encode a fixed display
    /// colour in the scene's storage units without bringing in the environment textures.
    #[must_use]
    pub fn exposure_buffers(&self) -> &[wgpu::Buffer; 2] {
        &self.exposure
    }

    /// Select the same resolved exposure side as the scene's forward pass.
    /// The runtime supplies that side with the contribution frame.
    #[must_use]
    pub fn group(&self, exposure_side: usize) -> Option<&wgpu::BindGroup> {
        self.groups.get(exposure_side)
    }

    /// The entries of [`Self::layout`], so a receiver can count its whole pipeline layout
    /// against the device's per-stage limits.
    #[must_use]
    pub fn layout_entries(&self) -> &[wgpu::BindGroupLayoutEntry] {
        &self.entries
    }

    /// Whether `cloud_factor(world_point)` reads the cloud field's Ground band: `None` when
    /// the products have no cloud field or the field has no band, `Some(false)` when the
    /// receiver omitted the band to fit the device's binding limits.
    #[must_use]
    pub fn reads_ground_band(&self) -> Option<bool> {
        self.ground_band.map(|band| band == GroundBand::Bound)
    }
}

/// A compute pass tracing direct sunlight only. It samples no sky, aerial volume,
/// diffuse irradiance, reflection or overlay charts. The transmission, exposure
/// and cloud field are the same publications as the receiver's full products.
pub struct DirectSun {
    /// Group layout for the direct irradiance and storage-scale operations.
    pub layout: wgpu::BindGroupLayout,
    /// Corresponding entries for whole-pipeline admission.
    pub entries: Vec<wgpu::BindGroupLayoutEntry>,
    groups: [wgpu::BindGroup; 2],
}

impl DirectSun {
    /// Select the resolved exposure side for the submitted view.
    #[must_use]
    pub fn group(&self, side: usize) -> Option<&wgpu::BindGroup> {
        self.groups.get(side)
    }

    /// The same declaration is used for device creation and portable budget tests.
    #[must_use]
    pub fn layout_entries(cloud: bool, ground: bool) -> Vec<wgpu::BindGroupLayoutEntry> {
        let stage = wgpu::ShaderStages::COMPUTE;
        let texture = |slot| {
            binding::texture(
                slot,
                stage,
                wgpu::TextureSampleType::Float { filterable: true },
                wgpu::TextureViewDimension::D2,
            )
        };
        let mut entries = vec![
            binding::uniform(0, stage, super::gpu::UNIFORM_BYTES),
            texture(1),
            binding::sampler(2, stage, wgpu::SamplerBindingType::Filtering),
            binding::uniform(10, stage, size_of::<[f32; 4]>() as u64),
            binding::uniform(11, stage, crate::abi::light::DIRECTIONAL_BYTES),
        ];
        if cloud {
            entries.extend([texture(13), binding::uniform(14, stage, 0)]);
            if ground {
                entries.extend(super::ground_band::GroundBandPrepared::layout(stage));
            }
        }
        entries
    }

    pub(crate) fn new(
        atmosphere: &AtmospherePrepared,
        device: &wgpu::Device,
        directional: &wgpu::Buffer,
        exposure: &[wgpu::Buffer; 2],
        cloud: Option<&super::CloudPrepared>,
        ground: bool,
    ) -> Self {
        let band = cloud
            .and_then(|field| field.band.as_ref())
            .filter(|_| ground);
        let entries = Self::layout_entries(cloud.is_some(), band.is_some());
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("direct Sun transport"),
            entries: &entries,
        });
        let (_, sampler, uniform) = atmosphere.aerial_sampled();
        let mut bindings = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::TextureView(atmosphere.transmittance_view()),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 11,
                resource: directional.as_entire_binding(),
            },
        ];
        if let Some(field) = cloud {
            bindings.extend([
                wgpu::BindGroupEntry {
                    binding: 13,
                    resource: wgpu::BindingResource::TextureView(&field.view),
                },
                wgpu::BindGroupEntry {
                    binding: 14,
                    resource: field.uniform.as_entire_binding(),
                },
            ]);
            if let Some(band) = band {
                bindings.extend(band.entries());
            }
        }
        let groups = std::array::from_fn(|side| {
            bindings.push(wgpu::BindGroupEntry {
                binding: 10,
                resource: exposure[side].as_entire_binding(),
            });
            let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("direct Sun transport"),
                layout: &layout,
                entries: &bindings,
            });
            bindings.pop();
            group
        });
        Self {
            layout,
            entries,
            groups,
        }
    }
}

#[derive(Clone, Copy)]
pub(crate) struct ProductSelection<'a> {
    pub(crate) far_aerial: bool,
    pub(crate) cloud: Option<&'a super::CloudPrepared>,
    pub(crate) reflection: bool,
    pub(crate) surface_sky: bool,
    /// Whether the cloud's Ground band, when it has one, is bound.
    pub(crate) ground_band: GroundBand,
    /// Prefer the same chart records in storage under receiver uniform pressure.
    pub(crate) charts: ChartBindings,
}

/// A receiver binds the Ground band, or omits it when its own bindings with the band's
/// exceed a per-stage limit of the device.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum GroundBand {
    Bound,
    Omitted,
}

pub(crate) fn create(
    atmosphere: &AtmospherePrepared,
    device: &wgpu::Device,
    directional: &wgpu::Buffer,
    environment_light: &wgpu::Buffer,
    exposure: &[wgpu::Buffer; 2],
    selection: ProductSelection<'_>,
) -> EnvironmentProducts {
    let ProductSelection {
        far_aerial,
        cloud,
        reflection,
        surface_sky,
        ground_band,
        charts,
    } = selection;
    let field_band = cloud.is_some_and(|cloud| cloud.band.is_some());
    let band = cloud
        .and_then(|cloud| cloud.band.as_ref())
        .filter(|_| ground_band == GroundBand::Bound);
    let visibility = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
    let buffer = |binding, bytes| binding::uniform(binding, visibility, bytes);
    let mut entries = vec![
        buffer(0, super::gpu::UNIFORM_BYTES),
        buffer(3, crate::abi::light::ENVIRONMENT_BYTES),
        buffer(10, size_of::<[f32; 4]>() as u64),
        buffer(11, crate::abi::light::DIRECTIONAL_BYTES),
    ];
    for (binding, view_dimension) in [
        (1, wgpu::TextureViewDimension::D2),
        (4, wgpu::TextureViewDimension::D2),
        (5, wgpu::TextureViewDimension::D2Array),
        (6, wgpu::TextureViewDimension::D2Array),
        (7, wgpu::TextureViewDimension::Cube),
        (8, wgpu::TextureViewDimension::D2),
    ] {
        entries.push(binding::texture(
            binding,
            visibility,
            wgpu::TextureSampleType::Float { filterable: true },
            view_dimension,
        ));
    }
    for binding in [2, 9] {
        entries.push(binding::sampler(
            binding,
            visibility,
            wgpu::SamplerBindingType::Filtering,
        ));
    }
    if let Some(cloud) = cloud {
        entries.extend([
            binding::texture(
                13,
                visibility,
                wgpu::TextureSampleType::Float { filterable: true },
                wgpu::TextureViewDimension::D2,
            ),
            buffer(14, cloud.uniform.size()),
        ]);
        if band.is_some() {
            entries.extend(super::ground_band::GroundBandPrepared::layout(visibility));
        }
    }
    // Bindings 7–9 are the filtered reflection pair and its sampler.
    // The chart records already have storage usage for their GPU writers.
    // Ground readers lend them as storage to fit WebGPU's uniform budget.
    // Keyed on the field's band, bound or not: the chart records stay storage for every
    // Ground weather reader, which is what keeps a band-less receiver inside the budget.
    let charts = if field_band {
        ChartBindings::Storage
    } else {
        charts
    };
    if atmosphere.has_overlay() {
        entries.extend(charts.layout(visibility));
    }
    let selected = |binding: u32| reflection || !(7..=9).contains(&binding);
    entries.retain(|entry| selected(entry.binding));
    let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
        label: Some("lent environment products"),
        entries: &entries,
    });
    let sky = atmosphere
        .textures
        .sky_view
        .create_view(&wgpu::TextureViewDescriptor::default());
    let (aerial, sampler, uniform) = atmosphere.aerial_sampled();
    let (cube, dfg, reflection_sampler) = atmosphere.reflection_sampled();
    let mut bindings = vec![
        wgpu::BindGroupEntry {
            binding: 0,
            resource: uniform.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::Sampler(sampler),
        },
        wgpu::BindGroupEntry {
            binding: 3,
            resource: environment_light.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 9,
            resource: wgpu::BindingResource::Sampler(reflection_sampler),
        },
        wgpu::BindGroupEntry {
            binding: 11,
            resource: directional.as_entire_binding(),
        },
    ];
    for (binding, view) in [
        (1, atmosphere.transmittance_view()),
        (4, &sky),
        (5, aerial[0]),
        (6, aerial[1]),
        (7, cube),
        (8, dfg),
    ] {
        bindings.push(wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    if let Some(cloud) = cloud {
        bindings.extend([
            wgpu::BindGroupEntry {
                binding: 13,
                resource: wgpu::BindingResource::TextureView(&cloud.view),
            },
            wgpu::BindGroupEntry {
                binding: 14,
                resource: cloud.uniform.as_entire_binding(),
            },
        ]);
        if let Some(band) = band {
            bindings.extend(band.entries());
        }
    }
    bindings.extend(atmosphere.chart_consumer_bindings());
    bindings.retain(|entry| selected(entry.binding));
    let groups = std::array::from_fn(|side| {
        bindings.push(wgpu::BindGroupEntry {
            binding: 10,
            resource: exposure[side].as_entire_binding(),
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("lent environment read-only products"),
            layout: &layout,
            entries: &bindings,
        });
        bindings.pop();
        group
    });
    let lighting = atmosphere.overlay_lighting();
    let program = ProductProgram {
        reflection,
        far_aerial,
        grid: atmosphere.view_volume.as_ref().map(|volume| volume.grid()),
        lighting,
        charts,
        surface_sky,
        cloud: cloud.map(|cloud| {
            let variant = cloud.variant();
            if band.is_some() {
                variant
            } else {
                variant.without_ground()
            }
        }),
    };
    let shader_source = program.source(0);
    EnvironmentProducts {
        layout,
        shader_source,
        program,
        groups,
        exposure: exposure.clone(),
        entries,
        ground_band: field_band.then_some(ground_band),
    }
}

pub(crate) fn library(far_aerial: bool) -> String {
    ProductProgram {
        reflection: true,
        far_aerial,
        grid: None,
        lighting: super::overlay::Lighting::Clear,
        charts: ChartBindings::Uniform,
        surface_sky: false,
        cloud: None,
    }
    .source(0)
}

impl ProductProgram {
    fn source(self, group: u32) -> String {
        let Self {
            reflection: _,
            far_aerial,
            grid,
            lighting,
            charts,
            surface_sky,
            cloud,
        } = self;
        let far_sky = if grid.is_some() {
            wgsl!("atmosphere/products_terminal.wgsl")
        } else if lighting == super::overlay::Lighting::OverlayAndHaze {
            wgsl!("atmosphere/overlay_aerial_terminal.wgsl")
        } else {
            "fn environment_far_sky(direction: vec3<f32>, uv: vec2<f32>) -> vec3<f32> {
            return environment_clear_sky_radiance(direction);
        }"
        };
        let far = if far_aerial {
            format!(
                "{}\n{far_sky}",
                wgsl!("atmosphere/products_aerial_far.wgsl")
            )
        } else {
            wgsl!("atmosphere/products_aerial.wgsl").to_owned()
        };
        let products = format!(
            "{}\n{}\n{}{}{}",
            wgsl!("directional_light.wgsl"),
            wgsl!("environment_light.wgsl"),
            wgsl!("atmosphere/products.wgsl"),
            far,
            super::overlay::reflection_product(lighting)
        );
        let sample = if grid.is_some() {
            wgsl!("atmosphere/volume_sample.wgsl")
        } else {
            wgsl!("synthetic_aerial_sample.wgsl")
        };
        let decode = if grid.is_some() {
            wgsl!("atmosphere/volume_aerial_decode.wgsl")
        } else if lighting == super::overlay::Lighting::OverlayAndHaze {
            wgsl!("atmosphere/overlay_aerial_decode.wgsl")
        } else {
            wgsl!("synthetic_aerial_decode.wgsl")
        };
        let grid =
            grid.map_or_default(|depth| depth.source(super::gpu::view_volume::NEAR_INTERVALS));
        let source = format!(
            "const ENVIRONMENT_GROUP: u32 = {group}u;\n{}\n{}\n{}\n{}\n{products}\n{}\n{}\n{sample}\n{}\n{decode}\n{grid}",
            wgsl!("atmosphere/storage.wgsl"),
            wgsl!("atmosphere/geometry.wgsl"),
            wgsl!(@common_body wgsl!(@bytes "atmosphere/sky_azimuth.wgsl")),
            wgsl!("atmosphere/irradiance.wgsl"),
            wgsl!("synthetic_sun.wgsl"),
            wgsl!("atmosphere/aerial_record.wgsl"),
            wgsl!("atmosphere/aerial_beyond.wgsl"),
        );
        let sky = if surface_sky && lighting != super::overlay::Lighting::Clear {
            "let ray = sky_cube_direction(direction, textureDimensions(sky_reflection, 0).x);
         let encoded = textureSampleLevel(sky_reflection, sky_reflection_sampler, ray, 0.0);
         return sample_overlay_reflection(encoded, ray, 0.0,
             atmosphere.sun_lux.w*atmosphere.colour_brightness.rgb*seen_brightness(atmosphere,encoded.rgb/SKY_LUT_GAIN));"
        } else {
            "return environment_clear_sky_radiance(direction);"
        };
        let source = format!(
            "{source}\nfn environment_sky_radiance(direction: vec3<f32>) -> vec3<f32> {{ {sky} }}"
        );
        let mut source = if lighting == super::overlay::Lighting::Clear {
            source
        } else {
            charts.source(&source, group)
        };
        if let Some(cloud) = cloud {
            source.push_str(&cloud.sampling_source_for(group, "atmosphere"));
        }
        source
    }
}

#[cfg(test)]
pub(super) mod tests;
