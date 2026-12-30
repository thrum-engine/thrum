//! Read-only scene inputs lent to a feature while it prepares its pipelines and views.
use super::{
    effect::draw::EffectDrawTarget,
    observation::ForwardIdentitySurface,
    shadow::SceneShadowSurface,
    views::{SecondarySceneSurface, SecondaryView},
};
use crate::synthetic::raytrace::radiance::HitRadianceProducts;

/// Only the owner of the prepared primary view can request reuse. A post
/// says which members changed, never which scene their resources belong to.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rebuild {
    Attachment,
    Replacement,
    InPlace,
}

/// Read-only description of a prepared scene's forward pass.
#[derive(Clone)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "what a prepared scene asks of its contributions, each on its own"
)]
pub struct SceneSurface<'a> {
    pub(crate) rebuild: Rebuild,
    /// Operations selected for the primary view, including its material reader.
    pub shader_config: crate::render_config::SceneShaderConfig,

    /// Pixel capacity of the prepared scene attachments, when preparing a frame host.
    pub render_capacity: Option<[u32; 2]>,
    /// Whether the prepared scene uses ray queries.
    pub ray_demand: bool,
    /// Whether a shader traces the prepared scene's rays, and so asks for a contribution's meshes as
    /// [`crate::synthetic::RayShape`]s. Never with [`Self::ray_demand`].
    pub ray_shape_demand: bool,
    /// Whether the prepared scene resolved radiance at a hit and builds a hit table.
    pub ray_hit_radiance_demand: bool,
    pub(crate) hit_radiance: Option<HitRadianceProducts>,
    /// Optional mesh-build observation for a contended diagnostic capture.
    #[cfg(all(feature = "creation-counters", target_os = "macos"))]
    pub ray_build_probe: Option<crate::features::rays::build_probe::RayBuildProbe>,
    /// Prepared pipeline surfaces for all slots, lent only to a contribution
    /// that opts in through [`FeatureCameras::secondary_views_enabled`](crate::contribution::FeatureCameras::secondary_views_enabled).
    pub secondary_surfaces: Vec<SecondarySceneSurface<'a>>,
    /// Only this contribution's declared slots, in declaration order. Clone a handle
    /// in `rebuild`, ask it in `encode_upload`, and bind its textures and record in
    /// the same frame's own passes. A handle from a replaced surface is obsolete.
    pub secondary_views: &'a [SecondaryView],
    /// The prepared light group and shader include the shared `cloud_factor`
    /// operation. Volume contributions apply it once per lit march sample.
    pub sun_optical_depth: bool,
    /// Optional ground wetness field shared with the forward material.
    pub wetness: Option<&'a crate::wetness::PreparedWetness>,
    /// Whether it can rain on the scene, whose light group then says how hard it does.
    pub rain: bool,
    /// The field filled by the scene's Sun-path provider.
    pub sun_path: Option<&'a crate::sun_path::SunPathTarget>,
    pub(crate) cloud: Option<&'a crate::atmosphere::CloudPrepared>,
    pub(crate) environment: Option<&'a crate::atmosphere::AtmospherePrepared>,
    pub(crate) directional: &'a wgpu::Buffer,
    pub(crate) environment_light: &'a wgpu::Buffer,
    pub(crate) exposure: &'a [wgpu::Buffer; 2],
    /// The device every scene resource belongs to.
    pub device: &'a crate::device::PipelineDevice,
    /// Compare before reusing any GPU loan. The numeric generation alone is local to one host.
    pub device_key: &'a crate::capabilities::DeviceGeneration,
    /// Previously submitted products that this scene may reuse.
    pub pool: &'a crate::device::DevicePool,
    /// That device's queue. Contributions may create resources; they never submit.
    pub queue: &'a wgpu::Queue,
    /// Device generation; resources from another generation must not be used.
    pub generation: u64,
    /// Adapter identity and backend facts of this generation.
    pub adapter: &'a wgpu::AdapterInfo,
    /// Device features and limits of this generation.
    pub features: wgpu::Features,
    /// Adapter execution flags; unknown on an adapter-less record.
    pub downlevel: Option<wgpu::DownlevelFlags>,
    /// Device limits of this generation.
    pub limits: wgpu::Limits,
    /// The generation's resolved recipe.
    pub recipe: crate::capabilities::Recipe,
    /// The composed WGSL of the scene's forward shader (lighting, materials and entry points).
    /// It holds [`material_hook_point`](crate::contribution::material_hook_point) exactly once.
    pub shader_source: &'a str,
    /// Original material shader for a prepared field whose tick is dry.
    pub dry_shader_source: Option<&'a str>,
    /// The forward pipeline layout: view, light, material and instance groups.
    pub pipeline_layout: &'a crate::device::PipelineInput<wgpu::PipelineLayout>,
    /// Group 0 (view) layout.
    pub view_layout: &'a wgpu::BindGroupLayout,
    /// The entries of [`Self::view_layout`], for counting a pipeline layout against the limits.
    pub view_entries: &'a [wgpu::BindGroupLayoutEntry],
    /// The main view's existing packed uniform at offset zero. Mesh-stage
    /// bindings apply the recording's `ContributionFrame::view_uniform_offset`.
    pub mesh_view_uniform: wgpu::BufferBinding<'a>,
    /// Group 1 (light) layout.
    pub light_layout: &'a wgpu::BindGroupLayout,
    /// Group 2 (material) layout: material records, four texture arrays and a sampler.
    pub material_layout: &'a wgpu::BindGroupLayout,
    /// The fragment entry selected for the prepared opaque surface.
    pub fragment_entry: &'static str,
    /// Colour attachments of the forward pass: scene radiance, motion and reactive.
    pub color_formats: [wgpu::TextureFormat; 3],
    /// Optional four-target continuation surface for contributors that write winning primitive codes.
    /// Present only when forward identity observation is requested and admitted for this device
    /// and contribution set.
    pub forward_identity: Option<ForwardIdentitySurface>,
    /// Optional separate ambient receiver pass for opaque geometry.
    pub ambient_receiver: Option<AmbientReceiverSurface>,
    /// Reverse-Z depth attachment (compare `Greater`, cleared to zero).
    pub depth_format: wgpu::TextureFormat,
    /// The existing Sun depth pass, when shadows are enabled for the scene.
    pub shadow: Option<SceneShadowSurface<'a>>,
    /// The Sun's near view under water, for the draws whose layer is
    /// [`SunLayerKey::Refracted`](crate::contribution::SunLayerKey::Refracted), where it needs other pipelines than `shadow`. It cuts casters
    /// off at both ends of its range, so that a treetop does not cover what lies on the bed below
    /// it. [`CasterTargets`](crate::contribution::CasterTargets) chooses between them.
    pub submerged_shadow: Option<SceneShadowSurface<'a>>,
    /// The faces of the cube round a lamp, when the scene's lamps cast shadows.
    pub lamp_shadow: Option<SceneShadowSurface<'a>>,
    /// What draws things with a game's own surface shaders, where the scene may have some.
    pub surfaces: Option<&'a crate::synthetic::surfaces::SurfaceStage>,
}

impl EffectDrawTarget {
    /// Prepare a single mip and layer of an effect-owned colour texture. Supply the same
    /// flattened mip/layer index in the graph access and the same blend choice in the pipeline.
    /// Views of the same declared resource must use the same backing texture.
    ///
    /// # Errors
    /// Refuses an unsupported attachment format, blend mode or subresource, or a
    /// memoryless texture whose contents cannot be stored by the executor.
    pub fn new(
        pass: &str,
        texture: &wgpu::Texture,
        mip: u32,
        layer: u32,
        clear: wgpu::Color,
        blend: bool,
        surface: &SceneSurface<'_>,
    ) -> Result<Self, crate::error::EffectGraphError> {
        Self::for_format(pass, texture, mip, layer, clear, blend, |format| {
            surface.texture_format(format)
        })
    }
}

impl SceneSurface<'_> {
    /// Portable format guarantees from the prepared generation's enabled features.
    #[must_use]
    pub fn texture_format(&self, format: wgpu::TextureFormat) -> wgpu::TextureFormatFeatures {
        format.guaranteed_format_features(self.features)
    }

    /// Shared GPU Sun-path target declared by this scene's provider, with its
    /// [`crate::atmosphere::GpuSunMapping`]. Absent for a CPU-fed diagnostic or no provider. A
    /// contribution creates its bindings here at rebuild and declares the
    /// target's actual writes, opaque reads and resource indices in its effect graph.
    pub fn sun_path_target(&self) -> Option<(wgpu::Texture, wgpu::Buffer)> {
        self.cloud
            .and_then(crate::atmosphere::CloudPrepared::gpu_target)
    }
    /// Scene-owned RGBA16Float cube faces. RGB is scattered radiance in scene units,
    /// and alpha is transmittance. Faces use the standard cube direction convention.
    pub fn sky_overlay_target(&self) -> Option<wgpu::Texture> {
        self.environment?.overlay_target()
    }

    /// Borrow the scene-allocated ground band target and its mapping uniform.
    /// Available only when the provider declares GPU-filled optical depth.
    pub fn ground_band_target(&self) -> Option<(wgpu::Texture, wgpu::Buffer)> {
        self.cloud?.band.as_ref()?.target()
    }

    /// Scene-owned storage and camera records for this frame's medium coefficients.
    /// A contribution fills this target before the view volume integrates it.
    pub fn view_volume_medium_target(&self) -> Option<crate::atmosphere::ViewVolumeMediumTarget> {
        self.environment
            .and_then(crate::atmosphere::AtmospherePrepared::medium_target)
    }

    /// Sample after opaque drawing, on a plane advertised by
    /// [crate::atmosphere::GroundBandMapping::with_reflected_sun].
    /// Each near interval holds the reflected solar kernel after the
    /// scene and terrain shadows in its alpha channel. Multiply by Sun
    /// irradiance once. The layers follow the forward volume grid.
    #[must_use]
    pub fn reflected_medium_sun(&self) -> Option<wgpu::TextureView> {
        self.environment
            .and_then(crate::atmosphere::AtmospherePrepared::reflected_medium_sun)
    }

    /// Borrow the scene's radiance-at-a-hit bindings and WGSL library when the
    /// scene resolved radiance at a hit. Returns `None` when not requested or
    /// when the device, recipe or contribution list did not admit rays.
    ///
    /// Pair the returned [`HitRadianceProducts`] at group 0 with cloud-aware
    /// [`crate::atmosphere::EnvironmentProducts`] from
    /// [`Self::environment_products_with_cloud`] or
    /// [`Self::environment_products_for_receiver`], because
    /// [`HitRadianceProducts::shader_source`] calls `cloud_factor(world_point)`
    /// whenever the scene has a `sun_optical_depth` provider.
    #[must_use]
    pub fn ray_hit_radiance(&self) -> Option<HitRadianceProducts> {
        self.hit_radiance.clone()
    }

    /// Borrow the atmosphere's physical lighting operations for an independent
    /// contribution pipeline. Creates read-only bindings on request, sharing
    /// the existing products. Scenes with authored or diagnostic light return
    /// `None`. Rebuild the result when this surface is replaced.
    #[must_use]
    pub fn environment_products(&self) -> Option<crate::atmosphere::EnvironmentProducts> {
        self.environment_products_impl(
            None,
            true,
            false,
            crate::atmosphere::products::GroundBand::Omitted,
            crate::atmosphere::overlay::ChartBindings::Uniform,
        )
    }

    /// Rebind an admitted receiver to this camera's sky, reflections and
    /// exposure. The receiver's ground-band and chart choices stay fixed.
    /// # Errors
    /// Rejects a missing atmosphere or a different receiver layout.
    pub fn camera_environment(
        &self,
        receiver: &crate::atmosphere::EnvironmentProducts,
    ) -> Result<crate::atmosphere::EnvironmentProducts, crate::error::frame::FrameError> {
        let air = self
            .environment
            .ok_or(crate::error::frame::FrameError::InvalidState(
                "a camera needs the prepared atmosphere",
            ))?;
        let products = crate::atmosphere::products::create(
            air,
            self.device,
            self.directional,
            self.environment_light,
            self.exposure,
            receiver.selection(self.cloud),
        );
        if products.layout_entries() != receiver.layout_entries() {
            return Err(crate::error::frame::FrameError::InvalidState(
                "a camera changed its environment layout",
            ));
        }
        Ok(products)
    }

    /// Borrow the environment for a lit receiver such as the water surface.
    /// Its directional sky lookup includes the active reflection overlay.
    /// When `sun_optical_depth` is true, the shader also provides
    /// `cloud_factor(world_point)`. Apply it to direct sunlight only. Under Ground weather
    /// that factor reads the Ground band at the receiver's own position.
    #[must_use]
    pub fn environment_products_with_cloud(
        &self,
    ) -> Option<crate::atmosphere::EnvironmentProducts> {
        self.environment_products_impl(
            self.cloud,
            true,
            true,
            crate::atmosphere::products::GroundBand::Bound,
            crate::atmosphere::overlay::ChartBindings::Uniform,
        )
    }

    /// [`Self::environment_products_with_cloud`] for a receiver whose own pipelines bind
    /// `receiver_groups` beside the scene's view group and these products. The products read
    /// the Ground band whenever every such pipeline layout fits the device's per-stage limits
    /// with it; otherwise they omit the band, and `cloud_factor` gives the field's attenuation
    /// above it. [`crate::atmosphere::EnvironmentProducts::reads_ground_band`] says which.
    /// Each item of `receiver_groups` is one pipeline's groups other than view and environment.
    /// When a receiver needs the uniform slots, the two overlay charts use their
    /// existing storage bindings, including on fronts without a Ground band.
    #[must_use]
    pub fn environment_products_for_receiver(
        &self,
        receiver_groups: &[&[&[wgpu::BindGroupLayoutEntry]]],
    ) -> Option<crate::atmosphere::EnvironmentProducts> {
        let products = self.environment_products_with_cloud()?;
        let mut uniform_pressure = false;
        let mut fits = true;
        for groups in receiver_groups {
            let mut layout = vec![self.view_entries, products.layout_entries()];
            layout.extend_from_slice(groups);
            let fragment = crate::binding::StageBindings::count(
                layout.iter().copied(),
                wgpu::ShaderStages::FRAGMENT,
            );
            uniform_pressure |=
                fragment.uniform_buffers > self.limits.max_uniform_buffers_per_shader_stage;
            fits &= crate::binding::StageBindings::fit_every_stage(&layout, &self.limits);
        }
        let lend_charts = uniform_pressure
            && self
                .environment
                .is_some_and(crate::atmosphere::AtmospherePrepared::has_overlay);
        if fits || (products.reads_ground_band() != Some(true) && !lend_charts) {
            Some(products)
        } else {
            self.environment_products_impl(
                self.cloud,
                true,
                true,
                crate::atmosphere::products::GroundBand::Omitted,
                crate::atmosphere::overlay::ChartBindings::Storage,
            )
        }
    }

    /// Bind only the resources used by direct Sun transport, retaining the
    /// receiving surface's choice of cloud Ground band.
    #[must_use]
    pub fn direct_sun(
        &self,
        receiver: &crate::atmosphere::EnvironmentProducts,
    ) -> Option<crate::atmosphere::DirectSun> {
        Some(crate::atmosphere::DirectSun::new(
            self.environment?,
            self.device,
            self.directional,
            self.exposure,
            self.cloud,
            receiver.reads_ground_band() == Some(true),
        ))
    }

    /// Sun visibility at a mean water exit from the Sun-path scene's cascades and
    /// height layer. Its resources are in the executor's bound view group.
    #[must_use]
    pub fn sun_path_visibility_shader(&self) -> &'static str {
        self.point_sun_visibility_shader(self.sun_path.is_some())
    }

    /// The scene's lent direct-Sun visibility at a surface point for a late draw.
    /// Provides a point sample, a filtered receiver footprint and the path
    /// under water. All return one when disabled or the scene has no Sun shadows.
    #[must_use]
    pub fn point_sun_visibility_shader(&self, enabled: bool) -> &'static str {
        if enabled && self.shadow.is_some() {
            concat!(
                include_str!(concat!(env!("OUT_DIR"), "/air_shadow.wgsl")),
                crate::shaders::wgsl!("records/shadow_cascades.wgsl"),
                "@group(0) @binding(2) var<uniform> shadows: ShadowCascades;\n",
                "@group(0) @binding(3) var shadow_maps: texture_depth_2d_array;\n",
                crate::shaders::wgsl!("synthetic/forward/point_sun.wgsl"),
                crate::shaders::wgsl!("synthetic/forward/submerged_sun.wgsl"),
            )
        } else {
            "fn point_sun_visibility(_point: vec3<f32>) -> f32 { return 1.0; }\n\
             fn point_sun_sample(_point: vec3<f32>, _filter_footprint: bool, _radius: f32) -> f32 { return 1.0; }\n\
             fn submerged_sun_visibility(_p: vec3<f32>, _exit: vec3<f32>, _dx: vec3<f32>, _dy: vec3<f32>) -> f32 { return 1.0; }"
        }
    }

    /// `rain_rings(at, footprint)`: the slope that falling drops give level water at a place in the
    /// world, and how rough the rings leave it that are smaller than `footprint` metres. Nothing where it
    /// cannot rain. `shadowed` says that the draw's source has
    /// [`Self::point_sun_visibility_shader`] enabled, which declares the record that it reads.
    #[must_use]
    pub fn rain_rings_shader(&self, shadowed: bool) -> &'static str {
        if self.rain && shadowed && self.shadow.is_some() {
            crate::shaders::wgsl!("synthetic/forward/rain_rings.wgsl")
        } else {
            "fn rain_rings(_at: vec2<f32>, _footprint: f32) -> vec3<f32> { return vec3(0.0); }\n"
        }
    }

    /// [`Self::shader_source`] with the scene's light as functions for a draw over the finished
    /// picture: `late_surface` for a mark on what the scene drew, and `late_ambient`, `late_sunlight`
    /// and `late_air` for what hangs before it. They need the view at group 0 and the light at group
    /// 1, as a [`AfterOpaqueKind::LitRender`](crate::contribution::AfterOpaqueKind::LitRender) pass has them. `None` for a scene without an atmosphere.
    #[must_use]
    pub fn late_light_source(&self) -> Option<String> {
        self.environment?;
        Some(crate::synthetic::scene_source::late(
            self.shader_config.recipe,
        ))
    }

    /// Borrow Sun, sky, diffuse and aerial products for a volume pipeline.
    /// Reflection is excluded from the bind group. The shader's entry points
    /// may use the other lighting operations and the scene storage scale.
    #[must_use]
    pub fn environment_transport_products(&self) -> Option<crate::atmosphere::EnvironmentProducts> {
        self.environment_products_impl(
            None,
            false,
            false,
            crate::atmosphere::products::GroundBand::Omitted,
            crate::atmosphere::overlay::ChartBindings::Uniform,
        )
    }

    fn environment_products_impl(
        &self,
        cloud: Option<&crate::atmosphere::CloudPrepared>,
        reflection: bool,
        surface_sky: bool,
        ground_band: crate::atmosphere::products::GroundBand,
        charts: crate::atmosphere::overlay::ChartBindings,
    ) -> Option<crate::atmosphere::EnvironmentProducts> {
        self.environment.map(|environment| {
            crate::atmosphere::products::create(
                environment,
                self.device,
                self.directional,
                self.environment_light,
                self.exposure,
                crate::atmosphere::products::ProductSelection {
                    far_aerial: self.cloud.is_some(),
                    cloud,
                    reflection,
                    surface_sky,
                    ground_band,
                    charts,
                },
            )
        })
    }
}

/// The receiver pass replays opaque geometry against final forward depth.
#[derive(Clone, Copy)]
pub struct AmbientReceiverSurface {
    /// Fragment entry in the same shader source as the forward pass.
    pub fragment_entry: &'static str,
    /// Its only colour target stores a world position and validity.
    pub color_format: wgpu::TextureFormat,
    /// The forward depth format. Use Equal and disable depth writes.
    pub depth_format: wgpu::TextureFormat,
}

/// Pieces of a prepared scene that a [`SceneSurface`] lends out.
pub(crate) struct SurfaceParts {
    pub(crate) shader_config: crate::render_config::SceneShaderConfig,
    pub(crate) shader_source: String,
    pub(crate) dry_shader_source: Option<String>,
    pub(crate) pipeline_layout: crate::device::PipelineInput<wgpu::PipelineLayout>,
    pub(crate) light_layout: crate::device::PipelineInput<wgpu::BindGroupLayout>,
    pub(crate) material_layout: crate::device::PipelineInput<wgpu::BindGroupLayout>,
    pub(crate) fragment_entry: &'static str,
}
