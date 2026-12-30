//! 3D programs assembled from a typed scene recipe and its lighting inputs.

use crate::{
    capabilities::{LampShadowMethod, RayProvider, SunShadowMethod},
    device::PipelineInput,
    render_config::{AtmosphereVariant, CloudVariant, SceneVariant, SunShadows},
    shaders::{
        CLUSTER_PROBE_WORKGROUP, RAY_QUERY_ENABLE, SECONDARY_RECORD, ShaderDevice,
        catalog::shader_catalog, compile, display, wgsl,
    },
};

impl SceneVariant {
    /// Compile the primary pass and return the source its contributions can extend.
    pub(crate) fn compile_primary(
        self,
        device: &crate::device::PipelineDevice,
        fail_pipeline: bool,
    ) -> (
        String,
        PipelineInput<wgpu::ShaderModule>,
        &'static str,
        crate::render_config::SceneShaderConfig,
    ) {
        let (source, module) = Shader::Scene(self).compile_with_source(
            device,
            "prepared synthetic shader ABI2",
            fail_pipeline,
        );
        let source = self.contributed(Shader::Scene, source);
        let entry = match self.shadows {
            SunShadows::Enabled => "shadowed_fragment",
            SunShadows::Disabled => "fragment",
        };
        (
            source,
            module,
            entry,
            crate::render_config::SceneShaderConfig::for_draw(self, false),
        )
    }

    fn program(self, secondary: bool, reader: &str) -> String {
        #[cfg(not(thrum_flat))]
        {
            crate::synthetic::scene_source::program(
                self,
                secondary,
                reader,
                cfg!(target_arch = "wasm32"),
            )
        }
        #[cfg(thrum_flat)]
        {
            let _ = (self, secondary, reader);
            crate::shaders::left_out().into_owned()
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

shader_catalog! {
    passes {
    Between => wgsl!("between.wgsl");
    Exposure => crate::synthetic::exposure::program::SHADER;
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
        crate::atmosphere::products::program::library(false),
        crate::synthetic::raytrace::program::hit_radiance(1, false),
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
    SoftSun => crate::synthetic::raytrace::program::soft_sun();
    CombinedVisibility => crate::synthetic::raytrace::program::combined_visibility();
    AmbientVisibility => crate::synthetic::raytrace::program::ambient_visibility();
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
    Stars => crate::synthetic::stars::program::shader_source();
    VolumeStars => format!(
        "{}\n{}",
        crate::synthetic::stars::program::shader_source(),
        wgsl!("synthetic/stars_volume.wgsl")
    );
    }
    products {
    ProbeVolumeGenerate => crate::synthetic::probe_volume::program::step_wgsl(&[
        wgsl!("synthetic/raytrace/batch_records.wgsl"),
        wgsl!("synthetic/probe_volume/grid.wgsl"),
        wgsl!("synthetic/probe_volume/generate.wgsl"),
    ]);
    ProbeRays => probe_rays(RayProvider::Hardware);
    ProbeRaysInCompute => probe_rays(RayProvider::Compute);
    ProbeVolumeBlend => crate::synthetic::probe_volume::program::step_wgsl(&[
        wgsl!("synthetic/raytrace/batch_records.wgsl"),
        wgsl!("synthetic/probe_volume/atlas.wgsl"),
        wgsl!("synthetic/probe_volume/grid.wgsl"),
        wgsl!("synthetic/probe_volume/blend.wgsl"),
    ]);
    ProbeVolumeWrite => crate::synthetic::probe_volume::program::step_wgsl(&[
        wgsl!("synthetic/probe_volume/write.wgsl"),
    ]);
    LaidGrain => crate::synthetic::laid::grain_source();
    MonitorSheet => wgsl!("synthetic/monitor_sheet.wgsl");
    LaidGrainHalving => wgsl!("synthetic/laid/halve.wgsl");
    }
    @variants {
        GroundBandExposure(variant: CloudVariant) => crate::synthetic::exposure::program::ground_band_source(variant);
        WorldLightExposure(variant: CloudVariant) => crate::synthetic::exposure::program::world_light_source(variant);
        Scene(variant: SceneVariant) => variant.program(false, wgsl!(@file "synthetic/forward/table.wgsl"));
        SecondaryScene(variant: SceneVariant) => variant.program(true, wgsl!(@file "synthetic/forward/table.wgsl"));
    }
}

impl Shader {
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
        &crate::atmosphere::products::program::library(false),
        &crate::synthetic::raytrace::program::hit_with_indirect(
            provider,
            1,
            false,
            &crate::synthetic::probe_volume::program::hit_indirect_wgsl(3),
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
