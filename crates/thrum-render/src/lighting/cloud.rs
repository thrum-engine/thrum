//! Sampling declarations for CPU and GPU cloud fields and their optional ground band.

use crate::{render_config::CloudVariant, shaders::wgsl};

impl CloudVariant {
    pub(crate) fn sampling_source(self) -> String {
        self.sampling_source_for(1, "aerial_frame")
    }

    pub(crate) fn sampling_source_for(self, group: u32, atmosphere: &str) -> String {
        self.source_with(group, atmosphere, "uniform")
    }

    /// The light step's own source, which may lend the band's mapping.
    pub(crate) fn forward_source(self, mapping: &str) -> String {
        self.source_with(1, "aerial_frame", mapping)
    }

    fn source_with(self, group: u32, atmosphere: &str, mapping_space: &str) -> String {
        let (plane, mapping) = if self.gpu() {
            (GPU_CLOUD_PLANE_SHADER_SOURCE, "GpuSunMapping")
        } else {
            (wgsl!("atmosphere/cloud.wgsl"), "CloudField")
        };
        let mut source = format!(
            "@group({group}) @binding(13) var cloud_optical_depth: texture_2d<f32>;
             @group({group}) @binding(14) var<uniform> cloud_field: {mapping};
"
        );
        if !self.gpu() {
            use std::fmt::Write as _;
            writeln!(
                source,
                "fn cloud_sun_direction() -> vec3<f32> {{ return {atmosphere}.sun_lux.xyz; }}"
            )
            .expect("write cloud source");
        }
        source.push_str(plane);
        if self.ground() {
            use std::fmt::Write as _;
            writeln!(
                source,
                "@group({group}) @binding(22) var ground_band: texture_3d<f32>;
                 @group({group}) @binding(23) var<{mapping_space}> ground_band_mapping: GroundBandMapping;"
            )
            .expect("write ground-band source");
            source.push_str(wgsl!("atmosphere/ground_band.wgsl"));
        } else {
            source.push_str(wgsl!("atmosphere/cloud_factor.wgsl"));
        }
        source
    }
}

/// Cloud sampling source shared by the synthetic and cooked draw shader assemblies.
pub const CLOUD_SHADER_SOURCE: &str = concat!(
    "@group(1) @binding(13) var cloud_optical_depth: texture_2d<f32>;
",
    "@group(1) @binding(14) var<uniform> cloud_field: CloudField;
",
    "fn cloud_sun_direction() -> vec3<f32> { return aerial_frame.sun_lux.xyz; }
",
    wgsl!("atmosphere/cloud.wgsl"),
    wgsl!("atmosphere/cloud_factor.wgsl")
);

/// Projection and moment reconstruction shared by a GPU cloud
/// shadow producer and every consuming material.
pub const GPU_CLOUD_SECTION_SHADER_SOURCE: &str = wgsl!("atmosphere/cloud_section.wgsl");

/// GPU Sun-path plane sampling. Shader assemblies supply the `cloud_field`
/// mapping, `cloud_optical_depth` texture and `aerial_sampler` bindings.
pub const GPU_CLOUD_PLANE_SHADER_SOURCE: &str = concat!(
    wgsl!("atmosphere/cloud_section.wgsl"),
    wgsl!("atmosphere/cloud_gpu.wgsl")
);
