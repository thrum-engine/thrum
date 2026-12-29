//! The environment-product shader program and the layout decisions it receives.
use crate::{render_config::ChartBindings, shaders::wgsl};

/// The program and its resources are selected together. An alternate
/// group changes declarations only, including borrowed cloud records.
#[derive(Clone, Copy, Debug)]
pub(super) struct ProductProgram {
    pub(super) reflection: bool,
    pub(super) far_aerial: bool,
    pub(super) grid: Option<crate::atmosphere::volume::DepthGrid>,
    pub(super) lighting: crate::atmosphere::charts::Lighting,
    pub(super) charts: ChartBindings,
    pub(super) surface_sky: bool,
    pub(super) cloud: Option<crate::render_config::CloudVariant>,
}

pub(crate) fn library(far_aerial: bool) -> String {
    ProductProgram {
        reflection: true,
        far_aerial,
        grid: None,
        lighting: crate::atmosphere::charts::Lighting::Clear,
        charts: ChartBindings::Uniform,
        surface_sky: false,
        cloud: None,
    }
    .source(0)
}

impl ProductProgram {
    pub(super) fn source(self, group: u32) -> String {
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
        } else if lighting == crate::atmosphere::charts::Lighting::OverlayAndHaze {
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
            crate::atmosphere::charts::reflection_product(lighting)
        );
        let sample = if grid.is_some() {
            wgsl!("atmosphere/volume_sample.wgsl")
        } else {
            wgsl!("synthetic_aerial_sample.wgsl")
        };
        let decode = if grid.is_some() {
            wgsl!("atmosphere/volume_aerial_decode.wgsl")
        } else if lighting == crate::atmosphere::charts::Lighting::OverlayAndHaze {
            wgsl!("atmosphere/overlay_aerial_decode.wgsl")
        } else {
            wgsl!("synthetic_aerial_decode.wgsl")
        };
        let grid =
            grid.map_or_default(|depth| depth.source(crate::atmosphere::volume::NEAR_INTERVALS));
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
        let sky = if surface_sky && lighting != crate::atmosphere::charts::Lighting::Clear {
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
        let mut source = if lighting == crate::atmosphere::charts::Lighting::Clear {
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
