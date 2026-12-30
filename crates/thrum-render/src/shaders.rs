//! Production WGSL recipes. The catalog also enumerates the sources reflected by the ABI checks.
use std::borrow::Cow;

use crate::device::PipelineInput;

#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(crate) mod counted_loops;
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(crate) mod covered_edges;

pub(crate) mod catalog;
pub(crate) mod display;
pub(crate) mod text;
pub(crate) use text::wgsl;

pub(crate) const CLUSTER_PROBE_WORKGROUP: u32 = 64;

pub(crate) use crate::render_config::CloudVariant;

pub(crate) use crate::render_config::AtmosphereVariant;

pub(crate) use crate::render_config::SceneVariant;

/// The answer for a 3D shader in a program that holds the 2D ones alone.
#[cold]
pub(crate) fn left_out() -> Cow<'static, str> {
    unreachable!("a program for 2D scenes asked for a 3D shader")
}

/// The complete shader vocabulary available to a sprite-only build.
/// Its consumers import this type. Compilation can suspend or move to
/// another thread without changing the set of permitted programs.
macro_rules! flat_shaders {
    ($($name:ident => $source:expr;)*) => {
        #[derive(Clone, Copy)]
        pub(crate) enum FlatShader {
            $($name,)*
        }

        impl FlatShader {
            pub(crate) fn source(self) -> Cow<'static, str> {
                match self { $(Self::$name => ($source).into(),)* }
            }

            pub(crate) fn compile(
                self,
                device: &impl ShaderDevice,
                label: &str,
            ) -> PipelineInput<wgpu::ShaderModule> {
                compile(device, label, self.source())
            }
        }

        pub(crate) fn flat_programs() -> impl Iterator<Item = (&'static str, FlatShader)> {
            [$(stringify!($name),)*].into_iter().zip([$(FlatShader::$name,)*])
        }
    };
}

flat_shaders! {
    Present => wgsl!("present.wgsl");
    Sprite => format!(
        "const SPRITE_MAX_MIP: f32 = {}.0;\nconst SPRITE_GUTTER: f32 = {}.0;\nconst SPRITE_PIXEL: u32 = {}u;\nconst SPRITE_DISC: u32 = {}u;\nconst SPRITE_BOX: u32 = {}u;\nconst SPRITE_PLATE: u32 = {}u;\nconst SPRITE_GLYPH: u32 = {}u;\nconst SPRITE_PIXEL_FILTER_RADIUS: f32 = {:?};\n{}{}",
        crate::render_config::sprite::SHEET_MAX_MIP,
        crate::render_config::sprite::SHEET_GUTTER,
        crate::render_config::sprite::SpriteSampling::Pixel as u32,
        crate::render_config::sprite::SPRITE_DISC_KIND,
        crate::render_config::sprite::SPRITE_BOX_KIND,
        crate::render_config::sprite::SPRITE_PLATE_KIND,
        crate::render_config::sprite::SPRITE_GLYPH_KIND,
        crate::render_config::sprite::PIXEL_FILTER_RADIUS,
        wgsl!("sprite/view.wgsl"),
        wgsl!("sprite/pass.wgsl")
    );
    SpriteInterface => format!("{}{}", FlatShader::Sprite.source(), wgsl!("sprite/interface.wgsl"));
    SpriteLit => format!("{}{}", FlatShader::Sprite.source(), wgsl!("sprite/lit.wgsl"));
    SpriteLights => format!("{}{}", wgsl!("sprite/view.wgsl"), wgsl!("sprite/light.wgsl"));
    CopyMarker => wgsl!("synthetic/readback/copy_marker.wgsl");
    DisplayReferred => display::DISPLAY_REFERRED_SHADER;
}

pub(crate) trait ShaderDevice {
    fn create_wgsl_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> PipelineInput<wgpu::ShaderModule>;
}

impl ShaderDevice for wgpu::Device {
    fn create_wgsl_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> PipelineInput<wgpu::ShaderModule> {
        PipelineInput::raw(self.create_shader_module(desc))
    }
}

impl ShaderDevice for crate::device::PipelineDevice {
    fn create_wgsl_module(
        &self,
        desc: wgpu::ShaderModuleDescriptor<'_>,
    ) -> PipelineInput<wgpu::ShaderModule> {
        self.create_shader_module(desc)
    }
}

pub(crate) fn compile(
    device: &impl ShaderDevice,
    label: &str,
    source: Cow<'_, str>,
) -> PipelineInput<wgpu::ShaderModule> {
    device.create_wgsl_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(source),
    })
}

#[cfg(target_arch = "wasm32")]
pub(crate) fn compile_saved(
    device: &impl ShaderDevice,
    text: String,
) -> PipelineInput<wgpu::ShaderModule> {
    compile(device, "a saved shader", text.into())
}

/// Compile the final composition of an effect or display lens through the same device catalog.
pub(crate) fn compile_effect<'a>(
    device: &impl ShaderDevice,
    label: &str,
    source: impl Into<Cow<'a, str>>,
) -> PipelineInput<wgpu::ShaderModule> {
    compile(device, label, source.into())
}

pub(crate) const SECONDARY_RECORD: &str = wgsl!("contribution/views/record.wgsl");
pub(crate) const RAY_QUERY_ENABLE: &str = "enable wgpu_ray_query;\n";

#[cfg(test)]
mod tests {
    #[test]
    fn rain_and_a_wet_field_share_one_material_operation() {
        let mut scene = crate::features::programs::light_variants()[4];
        scene.rain = true;
        for sun in [scene.sun_path, None] {
            scene.sun_path = sun;
            for translucent in [false, true] {
                scene.translucent = translucent;
                let source = Shader::Scene(scene).source();
                let module = wgpu::naga::front::wgsl::parse_str(&source)
                    .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
                wgpu::naga::valid::Validator::new(
                    wgpu::naga::valid::ValidationFlags::all(),
                    wgpu::naga::valid::Capabilities::all(),
                )
                .validate(&module)
                .unwrap_or_else(|e| panic!("{}", e.emit_to_string(&source)));
            }
        }
    }

    use super::CLUSTER_PROBE_WORKGROUP;
    use crate::shader_constants::{
        AERIAL_WORKGROUP_EDGE, ATMOSPHERE_EXTENTS, HISTORY_WORKGROUP, LUT_WORKGROUP_EDGE,
        PYRAMID_WORKGROUP_EDGE, RECONSTRUCTION_WORKGROUP_EDGE,
    };
    use crate::{features::programs::Shader, lighting::programs::Shader as Sky};

    #[test]
    fn a_band_less_receiver_keeps_its_field_and_storage_charts() {
        use super::CloudVariant;
        use crate::render_config::ChartBindings;
        // A receiver that drops the Ground band still samples the same plane field.
        assert!(matches!(
            CloudVariant::GpuGround.without_ground(),
            CloudVariant::Gpu
        ));
        assert!(matches!(
            CloudVariant::SampledGround.without_ground(),
            CloudVariant::Sampled
        ));
        assert!(matches!(
            CloudVariant::Gpu.without_ground(),
            CloudVariant::Gpu
        ));
        // The forward light group under Ground weather declares its charts as storage,
        // matching the layout `preparation` builds for the same scene.
        for variant in [CloudVariant::SampledGround, CloudVariant::GpuGround] {
            let source = ChartBindings::for_ground(variant.ground()).source("", 1);
            assert!(source.contains("var<storage, read> chart_lighting"));
        }
        let source = ChartBindings::for_ground(CloudVariant::Gpu.ground()).source("", 1);
        assert!(source.contains("var<uniform> chart_lighting"));
    }

    #[test]
    fn sky_view_ray_reads_zenith_row_from_host_extent() {
        use wgpu::naga::{Expression, Literal};

        let module = wgpu::naga::front::wgsl::parse_str(&Sky::AtmosphereLuts.source())
            .expect("production sky LUT WGSL");
        let (zenith, constant) = module
            .constants
            .iter()
            .find(|(_, constant)| constant.name.as_deref() == Some("SKY_ZENITH_ROW"))
            .expect("zenith row derived from the sky LUT height");
        assert!(matches!(
            module.global_expressions[constant.init],
            Expression::Literal(Literal::U32(row)) if row == ATMOSPHERE_EXTENTS[2][1] - 1
        ));
        let (_, ray) = module
            .functions
            .iter()
            .find(|(_, function)| function.name.as_deref() == Some("sky_view_ray"))
            .expect("sky LUT ray mapping");
        assert!(
            ray.expressions
                .iter()
                .any(|(_, expression)| matches!(*expression, Expression::Constant(handle) if handle == zenith)),
            "sky_view_ray must use the derived zenith row"
        );
    }

    #[test]
    fn lighting_and_display_functions_read_generated_parameters() {
        for (shader, function, expected) in [
            (
                Sky::AtmosphereLuts.source(),
                "medium_densities",
                &[
                    "RAYLEIGH_SCALE_HEIGHT",
                    "MIE_SCALE_HEIGHT",
                    "OZONE_CENTRE",
                    "OZONE_HALF_WIDTH",
                ][..],
            ),
            (
                Sky::AtmosphereLuts.source(),
                "night_terminal",
                &["NIGHT_TERMINAL_MAX_ALTITUDE"][..],
            ),
            (
                Sky::AtmosphereAerial.source(),
                "project_spectrum",
                &["REC709_LUMA"][..],
            ),
            (
                Shader::Display.source(),
                "exposure_zone",
                &["REC709_LUMA"][..],
            ),
            (Shader::Display.source(), "srgb_encode", &["SRGB_SLOPE"][..]),
            (Shader::Exposure.source(), "resolve", &["REC709_LUMA"][..]),
            (
                Shader::CameraEye.source(),
                "camera_ev",
                &["INCIDENT_METER_LUX_SCALE"][..],
            ),
            (
                Shader::CameraEye.source(),
                "key_stops",
                &["ADAPTED_LUX"][..],
            ),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(&shader).expect("production WGSL");
            let body = module
                .functions
                .iter()
                .map(|(_, body)| body)
                .chain(module.entry_points.iter().map(|entry| &entry.function))
                .find(|body| body.name.as_deref() == Some(function))
                .expect(function);
            for name in expected {
                assert!(
                    body.expressions.iter().any(|(_, expression)| {
                        matches!(*expression, wgpu::naga::Expression::Constant(handle)
                        if module.constants[handle].name.as_deref() == Some(name))
                    }),
                    "{function} must read {name}"
                );
            }
        }
    }

    #[test]
    fn composed_compute_entries_match_host_dispatch_dimensions() {
        let square = |edge| [edge, edge, 1];
        for (shader, names, workgroup) in [
            (
                Shader::History.source(),
                &["publish"][..],
                [HISTORY_WORKGROUP, 1, 1],
            ),
            (
                Shader::ClusterProbe.source(),
                &["copy_lists"][..],
                [CLUSTER_PROBE_WORKGROUP, 1, 1],
            ),
            (
                Sky::AtmosphereAerial.source(),
                &["aerial_main"][..],
                square(AERIAL_WORKGROUP_EDGE),
            ),
            (
                Sky::AtmosphereLuts.source(),
                &["transmittance_main", "multiple_main", "sky_main"][..],
                square(LUT_WORKGROUP_EDGE),
            ),
            (
                Shader::Pyramid.source(),
                &["pyramid_mip0", "pyramid_down"][..],
                square(PYRAMID_WORKGROUP_EDGE),
            ),
            (
                Shader::Reconstruction.source(),
                &["reconstruct"][..],
                square(RECONSTRUCTION_WORKGROUP_EDGE),
            ),
            (
                Shader::VolumeReconstruction.source(),
                &["reconstruct"][..],
                square(RECONSTRUCTION_WORKGROUP_EDGE),
            ),
            (
                Shader::Reference.source(),
                &["accumulate"][..],
                square(RECONSTRUCTION_WORKGROUP_EDGE),
            ),
        ] {
            let module = wgpu::naga::front::wgsl::parse_str(&shader).expect("production WGSL");
            for name in names {
                let entry = module
                    .entry_points
                    .iter()
                    .find(|entry| entry.name == *name)
                    .expect(name);
                assert_eq!(entry.workgroup_size, workgroup, "{name}");
            }
        }
    }
}
