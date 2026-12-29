//! Programs that light the sky, construct its charts, and filter its reflection.

use crate::{
    render_config::CloudVariant,
    shaders::{catalog::shader_catalog, wgsl},
};

shader_catalog! {
    fixed {
    EnvironmentProducts => crate::atmosphere::products::program::library(false);
    EnvironmentProductsFar => crate::atmosphere::products::program::library(true);
    AtmosphereLuts => crate::atmosphere::transport::lut_source();
    AtmosphereAerosolLuts => crate::atmosphere::transport::aerosol_lut_source();
    AtmosphereAerosolAerial => crate::atmosphere::transport::aerial_chart_source();
    AtmosphereVolumeSky => concat!(
        wgsl!("atmosphere/storage.wgsl"),
        wgsl!("atmosphere/geometry.wgsl"),
        wgsl!("atmosphere/common.wgsl"),
        wgsl!("atmosphere/volume_sky.wgsl"),
        "\nfn terminal_diffuse(uv: vec2<f32>) -> f32 { return 0.0; }"
    );
    AtmosphereMediumSky => concat!(
        wgsl!("atmosphere/storage.wgsl"),
        wgsl!("atmosphere/geometry.wgsl"),
        wgsl!("atmosphere/common.wgsl"),
        wgsl!("atmosphere/volume_sky.wgsl"),
        wgsl!("atmosphere/volume_sky_diffuse.wgsl")
    );
    AtmosphereDiffuse => wgsl!(@diffuse_producer concat!(
        "\n// thrum-wgsl-source: atmosphere/diffuse.wgsl\n",
        wgsl!(@bytes "atmosphere/diffuse.wgsl"),
        wgsl!(@bytes "atmosphere/diffuse_nodes.wgsl"),
        wgsl!(@bytes "atmosphere/diffuse_integrate.wgsl"),
        "\n// thrum-wgsl-end\n",
    ));
    AtmosphereAerial => crate::atmosphere::spectrum::EARTH
                .shader(concat!(
                    wgsl!("atmosphere/storage.wgsl"),
                    "\n",
                    wgsl!("atmosphere/geometry.wgsl"),
                    "\n",
                    wgsl!("atmosphere/common.wgsl"),
                    "\n",
                    wgsl!("atmosphere/transport.wgsl"),
                    "\n",
                    wgsl!("atmosphere/night.wgsl"),
                    "\n",
                    wgsl!("atmosphere/aerial.wgsl")
                ));
    AtmosphereSky => concat!(
                concat!(
                    wgsl!("atmosphere/storage.wgsl"),
                    "\n",
                    concat!(
                        wgsl!("atmosphere/geometry.wgsl"),
                        "\n",
                        wgsl!("atmosphere/common.wgsl")
                    )
                ),
                "\n",
                wgsl!("atmosphere/sky.wgsl")
            );
    AtmosphereReflection => crate::atmosphere::reflection::programs::cube_source();
    AtmosphereOverlayReflection => crate::atmosphere::charts::reflection_source();
    AtmosphereGovernedReflection => crate::atmosphere::reflection::programs::governed_cube_source();
    AtmosphereReflectionChain => crate::atmosphere::reflection::programs::build_source(false);
    AtmosphereOverlayReflectionChain => crate::atmosphere::reflection::programs::build_source(true);
    AtmosphereReflectionFilter => crate::atmosphere::reflection::programs::filter_source(false);
    AtmosphereOverlayReflectionFilter => crate::atmosphere::reflection::programs::filter_source(true);
    AtmosphereDfg => crate::atmosphere::reflection::programs::dfg_source();
    }
    @variants {
        ViewVolume(cascades: bool, cloud: CloudVariant, medium: Option<crate::render_config::DepthGrid>, near: u32) =>
            crate::atmosphere::volume::source(cascades, cloud, medium, near);
        AtmosphereChartOverlay(haze: bool, cloud: CloudVariant) =>
            crate::atmosphere::charts::chart_overlay_source(haze, cloud);
        AtmosphereOverlayDiffuse(haze: bool, cloud: CloudVariant) =>
            crate::atmosphere::charts::diffuse_source(haze, cloud);
    }
}
