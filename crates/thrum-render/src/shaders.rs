//! Production WGSL recipes. The catalog also enumerates the sources reflected by the ABI checks.
use std::borrow::Cow;

use crate::{
    capabilities::{LampShadowMethod, RayProvider, SunShadowMethod},
    device::PipelineInput,
    render_config::SunShadows,
};

#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(crate) mod counted_loops;
#[cfg(any(test, target_os = "macos", target_os = "ios"))]
pub(crate) mod covered_edges;

pub(crate) mod display;
mod text;
pub(crate) use text::wgsl;

pub(crate) const CLUSTER_PROBE_WORKGROUP: u32 = 64;

pub(crate) use crate::render_config::CloudVariant;

impl CloudVariant {
    pub(crate) fn from_provider(provider: Option<&crate::atmosphere::SunOpticalDepth>) -> Self {
        match provider {
            Some(field) if field.has_ground_band() => {
                if field.gpu_written() {
                    Self::GpuGround
                } else {
                    Self::SampledGround
                }
            }
            Some(field) if field.gpu_written() => Self::Gpu,
            Some(_) => Self::Sampled,
            None => Self::Absent,
        }
    }

    pub(crate) fn sampling_source(self) -> String {
        self.sampling_source_for(1, "aerial_frame")
    }

    pub(crate) fn sampling_source_for(self, group: u32, atmosphere: &str) -> String {
        self.source_with(group, atmosphere, "uniform")
    }

    /// The light step's own source, which may lend the band's mapping.
    pub(crate) fn forward_source(self, charts: crate::render_config::ChartBindings) -> String {
        let mapping = charts.space(crate::light_group::GROUND_BAND_MAPPING);
        self.source_with(1, "aerial_frame", mapping)
    }

    fn source_with(self, group: u32, atmosphere: &str, mapping_space: &str) -> String {
        let (plane, mapping) = if self.gpu() {
            (
                crate::atmosphere::GPU_CLOUD_PLANE_SHADER_SOURCE,
                "GpuSunMapping",
            )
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

pub(crate) use crate::render_config::AtmosphereVariant;

pub(crate) use crate::render_config::SceneVariant;

impl SceneVariant {
    fn program(self, secondary: bool, reader: &str) -> String {
        #[cfg(not(thrum_flat))]
        if secondary {
            crate::synthetic::secondary::material_program(self, reader)
        } else {
            crate::synthetic::scene_source::material_program(self, reader)
        }
        #[cfg(thrum_flat)]
        {
            let _ = (secondary, reader);
            left_out().into_owned()
        }
    }

    /// A composed forward source with its surfaces made by rule, where this variant has them, for the
    /// picture or a view beside it.
    pub(crate) fn laid(self, source: String, beside: bool) -> String {
        if self.laid {
            crate::synthetic::laid::compose(&source, beside)
        } else {
            source
        }
    }

    /// The text that contributions are composed from. They bring their own materials, so it holds none
    /// of the surfaces made by rule.
    pub(crate) fn contributed(self, shader: fn(Self) -> Shader, own: String) -> String {
        if self.laid || self.view_sheet {
            shader(Self {
                laid: false,
                view_sheet: false,
                ..self
            })
            .source()
            .into_owned()
        } else {
            own
        }
    }
}

impl crate::render_config::SceneShaderConfig {
    /// Select and assemble this view's complete shader.
    #[must_use]
    pub fn source(self) -> String {
        let shader = if self.secondary {
            Shader::SecondaryScene(self.recipe)
        } else {
            Shader::Scene(self.recipe)
        };
        shader.source().into_owned()
    }
    /// A complete forward program apart from its one material provider.
    /// Append a module defining `fetch_material(input: VertexOutput) -> MaterialRecord`.
    /// The same provider serves the detail-normal and ordinary paths.
    #[must_use]
    pub fn material_program(self) -> String {
        self.recipe.program(self.secondary, "")
    }

    /// Representative configurations for feature contract tests. Each is
    /// assembled by the same catalog used by the device.
    #[doc(hidden)]
    #[must_use]
    pub fn examples() -> Vec<Self> {
        let mut configs = Vec::new();
        for variant in light_variants() {
            configs.push(Self::for_draw(variant, false));
            configs.push(Self::for_draw(variant, true));
        }
        let base = light_variants()[5];
        for sun in [SunShadowMethod::Maps, SunShadowMethod::Traced] {
            for lamps in [
                None,
                Some(LampShadowMethod::Drawn),
                Some(LampShadowMethod::Traced),
            ] {
                configs.push(Self::for_draw(
                    SceneVariant {
                        sun,
                        lamps,
                        cloud: CloudVariant::Absent,
                        ..base
                    },
                    false,
                ));
            }
        }
        configs.push(Self::for_draw(
            SceneVariant {
                shadows: SunShadows::Disabled,
                cloud: CloudVariant::Absent,
                ..base
            },
            false,
        ));
        configs
    }
}

/// The answer for a 3D shader in a program that holds the 2D ones alone.
#[cold]
fn left_out() -> Cow<'static, str> {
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

macro_rules! shader_catalog {
    ($($name:ident => $source:expr;)*) => {
        #[derive(Clone, Copy)]
        pub(crate) enum Shader {
            $($name,)*
            Scene(SceneVariant),
            SecondaryScene(SceneVariant),
            ViewVolume(bool, CloudVariant, Option<crate::render_config::DepthGrid>, u32),
            AtmosphereOverlayDiffuse(bool, CloudVariant),
            AtmosphereChartOverlay(bool, CloudVariant),
            GroundBandExposure(CloudVariant),
            WorldLightExposure(CloudVariant),
        }

        impl Shader {
            pub(crate) fn source(self) -> Cow<'static, str> {
                match self {
                    $(Self::$name => {
                        if cfg!(thrum_flat) { left_out() } else { ($source).into() }
                    })*
                    #[cfg(thrum_flat)]
                    _ => left_out(),
                    #[cfg(not(thrum_flat))]
                    Self::GroundBandExposure(variant) => crate::synthetic::exposure::ground_band_source(variant).into(),
                    #[cfg(not(thrum_flat))]
                    Self::WorldLightExposure(variant) => crate::synthetic::exposure::world_light_source(variant).into(),
                    #[cfg(not(thrum_flat))]
                    Self::Scene(variant) => variant.program(false,wgsl!(@file "synthetic/forward/table.wgsl")).into(),
                    #[cfg(not(thrum_flat))]
                    Self::ViewVolume(cascades, cloud, medium, near) => crate::atmosphere::gpu::view_volume::source(cascades, cloud, medium, near).into(),
                    #[cfg(not(thrum_flat))]
                    Self::AtmosphereChartOverlay(haze, cloud) => crate::atmosphere::overlay::chart_overlay_source(haze, cloud).into(),
                    #[cfg(not(thrum_flat))]
                    Self::AtmosphereOverlayDiffuse(haze, cloud) => crate::atmosphere::overlay::diffuse_source(haze, cloud).into(),
                    #[cfg(not(thrum_flat))]
                    Self::SecondaryScene(variant) => variant.program(true,wgsl!(@file "synthetic/forward/table.wgsl")).into(),
                }
            }
        }

        pub(crate) fn fixed_shaders() -> impl Iterator<Item = (&'static str, Shader)> {
            [$(stringify!($name),)*].into_iter().zip([$(Shader::$name,)*])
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

shader_catalog! {
    Between => wgsl!("between.wgsl");
    Exposure => crate::synthetic::exposure::SHADER;
    Temporal => wgsl!("synthetic/temporal.wgsl");
    History => wgsl!("synthetic/history_gpu.wgsl");
    NativeWitness => wgsl!("synthetic/native_witness.wgsl");
    Shadow => wgsl!("synthetic/shadow.wgsl");
    ClusterProbe => format!(
        "const CLUSTER_PROBE_WORKGROUP: u32 = {}u;\n{}",
        CLUSTER_PROBE_WORKGROUP,
        wgsl!("synthetic/cluster_probe.wgsl")
    );
    PickDepth => wgsl!("synthetic/pick_depth.wgsl");
    Cluster => wgsl!("synthetic/cluster.wgsl");
    RayBuild => wgsl!("synthetic/raytrace/build_probe.wgsl");
    RayView => wgsl!("synthetic/raytrace/view.wgsl");
    RayReflectionView => format!(
        "{}\n{}\n{}\n{}\n{}",
        RAY_QUERY_ENABLE,
        wgsl!("records/view_aux.wgsl"),
        crate::atmosphere::products::library(false),
        crate::synthetic::HitRadianceProducts::shader_source_for(1, false),
        wgsl!("synthetic/raytrace/view_reflection.wgsl"),
    );
    LampMaps => format!(
        "{}\n{}\n{}\n{}\n{}",
        RAY_QUERY_ENABLE,
        wgsl!("synthetic/lamp_shadows/body.wgsl"),
        wgsl!("synthetic/lamp_shadows/map.wgsl"),
        wgsl!("synthetic/lamp_shadows/faces.wgsl"),
        wgsl!("synthetic/lamp_shadows/trace.wgsl"),
    );
    LampCasters => format!(
        "const LAMP_CASTER_BITS: u32 = {bits}u;\nconst LAMP_CASTER_SLOT: u32 = {slot}u;\n{}\n{}\n{}",
        wgsl!("synthetic/lamp_shadows/body.wgsl"),
        wgsl!("synthetic/lamp_shadows/map.wgsl"),
        wgsl!("synthetic/lamp_shadows/casters.wgsl"),
        bits = crate::records::LAMP_CASTER_BITS,
        slot = (1_u32 << crate::records::LAMP_CASTER_BITS) - 1,
    );
    LampFold => concat!(
        wgsl!("synthetic/lamp_shadows/map.wgsl"),
        wgsl!("synthetic/lamp_shadows/faces.wgsl"),
        wgsl!("synthetic/lamp_shadows/fold.wgsl"),
    );
    SoftSun => crate::synthetic::soft_sun_shader();
    CombinedVisibility => crate::synthetic::combined_visibility_shader();
    AmbientVisibility => crate::synthetic::ambient_visibility_shader();
    ScreenOcclusion => concat!(
        wgsl!("synthetic/raytrace/ambient_common.wgsl"),
        wgsl!("synthetic/screen_occlusion.wgsl"),
        "fn sample_contact(position: vec2<f32>, normal: vec3<f32>, here: vec3<f32>, delta: vec3<f32>, falloff: f32, cosine: f32, sectors: u32) {}
         fn store_contact(texel: vec2<i32>, visibility: f32) { textureStore(gathered_out, texel, vec4(0.0, 0.0, 0.0, visibility)); }",
    );
    ScreenBounce => concat!(
        wgsl!("synthetic/raytrace/ambient_common.wgsl"),
        wgsl!("synthetic/screen_occlusion.wgsl"),
        wgsl!("synthetic/screen_bounce.wgsl"),
    );
    CameraBloom => concat!(
        wgsl!("synthetic/camera_bloom/source.wgsl"),
        wgsl!("synthetic/camera_bloom.wgsl"),
    );
    CameraEye => concat!(
        wgsl!(@lighting_constants),
        include_str!(concat!(env!("OUT_DIR"), "/exposure_modes.wgsl")),
        wgsl!("records/exposure.wgsl"),
        wgsl!("synthetic/exposure_light.wgsl"),
        wgsl!("synthetic/camera_eye.wgsl")
    );
    ScreenReflectionCopy => concat!(
        wgsl!("synthetic/screen_reflection/kept.wgsl"),
        wgsl!("synthetic/screen_reflection/copy.wgsl"),
    );
    Visibility => visibility_source();
    Pyramid => concat!(
        include_str!(concat!(env!("OUT_DIR"), "/pyramid.wgsl")),
        wgsl!("visibility/pyramid.wgsl")
    );
    Casters => casters_source();
    SecondaryVisibility => secondary_visibility_source();
    AirShadow => concat!(
                    wgsl!("directional_light.wgsl"),
                    "\n",
                    wgsl!("synthetic/air_shadow.wgsl")
                );
    Reconstruction => wgsl!("synthetic/taau.wgsl");
    VolumeReconstruction => wgsl!(@reconstruction "true");
    Reference => wgsl!("synthetic/reference.wgsl");
    Display => display::SHADER;
    DisplayGlow => display::GLOW_SHADER;
    Marks => wgsl!("synthetic/marks.wgsl");
    DisplayPattern => wgsl!("synthetic/display/capture_pattern.wgsl");
    Stars => crate::synthetic::stars::shader_source();
    VolumeStars => format!(
        "{}\n{}",
        crate::synthetic::stars::shader_source(),
        wgsl!("synthetic/stars_volume.wgsl")
    );
    EnvironmentProducts => crate::atmosphere::products::library(false);
    EnvironmentProductsFar => crate::atmosphere::products::library(true);
    AtmosphereLuts => crate::atmosphere::gpu::lut_source();
    AtmosphereAerosolLuts => crate::atmosphere::gpu::aerosol::lut_source();
    AtmosphereAerosolAerial => crate::atmosphere::gpu::aerosol::aerial_chart_source();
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
    AtmosphereReflection => crate::atmosphere::reflection::cube_source();
    AtmosphereOverlayReflection => crate::atmosphere::overlay::reflection_source();
    AtmosphereGovernedReflection => crate::atmosphere::reflection::governed_cube_source();
    AtmosphereReflectionChain => crate::atmosphere::reflection::chain::build_source(false);
    AtmosphereOverlayReflectionChain => crate::atmosphere::reflection::chain::build_source(true);
    AtmosphereReflectionFilter => crate::atmosphere::reflection::chain::filter_source(false);
    AtmosphereOverlayReflectionFilter => crate::atmosphere::reflection::chain::filter_source(true);
    AtmosphereDfg => crate::atmosphere::reflection::dfg_source();
    ProbeVolumeGenerate => crate::synthetic::probe_volume::step_wgsl(&[
        wgsl!("synthetic/raytrace/batch_records.wgsl"),
        wgsl!("synthetic/probe_volume/grid.wgsl"),
        wgsl!("synthetic/probe_volume/generate.wgsl"),
    ]);
    ProbeRays => probe_rays(RayProvider::Hardware);
    ProbeRaysInCompute => probe_rays(RayProvider::Compute);
    ProbeVolumeBlend => crate::synthetic::probe_volume::step_wgsl(&[
        wgsl!("synthetic/raytrace/batch_records.wgsl"),
        wgsl!("synthetic/probe_volume/atlas.wgsl"),
        wgsl!("synthetic/probe_volume/grid.wgsl"),
        wgsl!("synthetic/probe_volume/blend.wgsl"),
    ]);
    ProbeVolumeWrite => crate::synthetic::probe_volume::step_wgsl(&[
        wgsl!("synthetic/probe_volume/write.wgsl"),
    ]);
    LaidGrain => crate::synthetic::laid::grain_source();
    MonitorSheet => wgsl!("synthetic/monitor_sheet.wgsl");
    LaidGrainHalving => wgsl!("synthetic/laid/halve.wgsl");
}

impl Shader {
    pub(crate) fn compile(
        self,
        device: &impl ShaderDevice,
        label: &str,
    ) -> PipelineInput<wgpu::ShaderModule> {
        compile(device, label, self.source())
    }

    pub(crate) fn compile_with_source(
        self,
        device: &impl ShaderDevice,
        label: &str,
        inject_failure: bool,
    ) -> (String, PipelineInput<wgpu::ShaderModule>) {
        let source = self.source().into_owned();
        let module = compile(
            device,
            label,
            if inject_failure {
                "intentionally invalid WGSL".into()
            } else {
                source.as_str().into()
            },
        );
        (source, module)
    }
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

fn compile(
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

pub(crate) fn compile_ray_reflection_view(
    device: &impl ShaderDevice,
    environment_source: &str,
    hit_radiance_source: &str,
) -> PipelineInput<wgpu::ShaderModule> {
    let source = format!(
        "{}\n{}\n{}\n{}\n{}",
        RAY_QUERY_ENABLE,
        wgsl!("records/view_aux.wgsl"),
        environment_source,
        hit_radiance_source,
        wgsl!("synthetic/raytrace/view_reflection.wgsl"),
    );
    compile(device, "traced reflection view", source.into())
}

fn ray_batch_source(
    provider: RayProvider,
    environment_source: &str,
    hit_radiance_source: &str,
) -> String {
    format!(
        "{}\n{}\n{}\n{}\n{}",
        match provider {
            RayProvider::Hardware => RAY_QUERY_ENABLE,
            RayProvider::Compute => "",
        },
        environment_source,
        hit_radiance_source,
        wgsl!("synthetic/raytrace/batch_records.wgsl"),
        wgsl!("synthetic/raytrace/batch.wgsl"),
    )
}

/// The probe volume's rays as `provider` traces them, in a scene without clouds.
fn probe_rays(provider: RayProvider) -> String {
    ray_batch_source(
        provider,
        &crate::atmosphere::products::library(false),
        &crate::synthetic::HitRadianceProducts::shader_source_with_indirect(
            provider,
            1,
            false,
            &crate::synthetic::probe_volume::hit_indirect_wgsl(3),
        ),
    )
}

pub(crate) fn compile_ray_batch(
    device: &impl ShaderDevice,
    provider: RayProvider,
    environment_source: &str,
    hit_radiance_source: &str,
) -> PipelineInput<wgpu::ShaderModule> {
    let source = ray_batch_source(provider, environment_source, hit_radiance_source);
    compile(device, "ray batch compute", source.into())
}

fn visibility_source() -> &'static str {
    concat!(wgsl!("visibility.wgsl"), wgsl!("visibility/occlusion.wgsl"))
}

fn casters_source() -> String {
    format!(
        "{}{}",
        visibility_source(),
        wgsl!("visibility/casters.wgsl")
    )
}

pub(crate) const SECONDARY_RECORD: &str = wgsl!("contribution/views/record.wgsl");
pub(crate) const RAY_QUERY_ENABLE: &str = "enable wgpu_ray_query;\n";

fn secondary_visibility_source() -> String {
    let base = concat!(wgsl!(@visibility_body), wgsl!("visibility/occlusion.wgsl"));
    format!(
        "{base}\n{}\n{}",
        SECONDARY_RECORD,
        wgsl!("visibility/secondary.wgsl")
    )
}

// Exercise the provider seams without depending on the crates that implement them.
pub(crate) fn light_variants() -> [SceneVariant; 6] {
    use crate::render_config::Lighting;
    const PATH: &str = "fn sun_path(point: vec3<f32>, toward_sun: vec3<f32>) -> SunPathSample {
        let uv = point.xz * sun_path_mapping.window.w;
        let field = textureSampleLevel(sun_path_field, sun_path_sampler, uv, 0, 0.0);
        let level = textureLoad(sun_path_columns, vec2<i32>(0), 0).x;
        return SunPathSample(point, field.x, point.y < level);
    }";
    const WET: &str = "fn wet_material(p: vec3<f32>, n: vec3<f32>, base: vec3<f32>, roughness: f32, metalness: f32) -> vec4<f32> {
        return vec4<f32>(base, roughness * textureLoad(wetness_field, vec2<i32>(0), 0).x);
    }";
    let base = SceneVariant {
        lighting: Lighting::Clear,
        charts: crate::render_config::ChartBindings::Uniform,
        atmosphere: AtmosphereVariant::Shadowed,
        cloud: CloudVariant::Gpu,
        wetness: None,
        sun_path: None,
        shadows: SunShadows::Enabled,
        mapped_sun: crate::render_config::MappedSunFilter::WideGather,
        sun: SunShadowMethod::Maps,
        lamps: None,
        soft_sun: false,
        occlusion: None,
        bounce: false,
        probes: false,
        translucent: false,
        reflections: false,
        laid: false,
        view_sheet: false,
        rain: false,
    };
    [
        SceneVariant {
            lighting: Lighting::Overlay,
            ..base
        },
        SceneVariant {
            lighting: Lighting::OverlayAndHaze,
            ..base
        },
        SceneVariant {
            sun_path: Some(PATH),
            ..base
        },
        SceneVariant {
            wetness: Some(crate::render_config::FieldProgram::Global(WET)),
            ..base
        },
        SceneVariant {
            lighting: Lighting::OverlayAndHaze,
            cloud: CloudVariant::GpuGround,
            charts: crate::render_config::ChartBindings::Storage,
            wetness: Some(crate::render_config::FieldProgram::Global(WET)),
            sun_path: Some(PATH),
            ..base
        },
        SceneVariant { rain: true, ..base },
    ]
}

#[cfg(test)]
mod tests {
    #[test]
    fn rain_and_a_wet_field_share_one_material_operation() {
        let mut scene = super::light_variants()[4];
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

    use super::{CLUSTER_PROBE_WORKGROUP, Shader};
    use crate::shader_constants::{
        AERIAL_WORKGROUP_EDGE, ATMOSPHERE_EXTENTS, HISTORY_WORKGROUP, LUT_WORKGROUP_EDGE,
        PYRAMID_WORKGROUP_EDGE, RECONSTRUCTION_WORKGROUP_EDGE,
    };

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

        let module = wgpu::naga::front::wgsl::parse_str(&Shader::AtmosphereLuts.source())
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
                Shader::AtmosphereLuts,
                "medium_densities",
                &[
                    "RAYLEIGH_SCALE_HEIGHT",
                    "MIE_SCALE_HEIGHT",
                    "OZONE_CENTRE",
                    "OZONE_HALF_WIDTH",
                ][..],
            ),
            (
                Shader::AtmosphereLuts,
                "night_terminal",
                &["NIGHT_TERMINAL_MAX_ALTITUDE"][..],
            ),
            (
                Shader::AtmosphereAerial,
                "project_spectrum",
                &["REC709_LUMA"][..],
            ),
            (Shader::Display, "exposure_zone", &["REC709_LUMA"][..]),
            (Shader::Display, "srgb_encode", &["SRGB_SLOPE"][..]),
            (Shader::Exposure, "resolve", &["REC709_LUMA"][..]),
            (
                Shader::CameraEye,
                "camera_ev",
                &["INCIDENT_METER_LUX_SCALE"][..],
            ),
            (Shader::CameraEye, "key_stops", &["ADAPTED_LUX"][..]),
        ] {
            let module =
                wgpu::naga::front::wgsl::parse_str(&shader.source()).expect("production WGSL");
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
            (Shader::History, &["publish"][..], [HISTORY_WORKGROUP, 1, 1]),
            (
                Shader::ClusterProbe,
                &["copy_lists"][..],
                [CLUSTER_PROBE_WORKGROUP, 1, 1],
            ),
            (
                Shader::AtmosphereAerial,
                &["aerial_main"][..],
                square(AERIAL_WORKGROUP_EDGE),
            ),
            (
                Shader::AtmosphereLuts,
                &["transmittance_main", "multiple_main", "sky_main"][..],
                square(LUT_WORKGROUP_EDGE),
            ),
            (
                Shader::Pyramid,
                &["pyramid_mip0", "pyramid_down"][..],
                square(PYRAMID_WORKGROUP_EDGE),
            ),
            (
                Shader::Reconstruction,
                &["reconstruct"][..],
                square(RECONSTRUCTION_WORKGROUP_EDGE),
            ),
            (
                Shader::VolumeReconstruction,
                &["reconstruct"][..],
                square(RECONSTRUCTION_WORKGROUP_EDGE),
            ),
            (
                Shader::Reference,
                &["accumulate"][..],
                square(RECONSTRUCTION_WORKGROUP_EDGE),
            ),
        ] {
            let module =
                wgpu::naga::front::wgsl::parse_str(&shader.source()).expect("production WGSL");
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
