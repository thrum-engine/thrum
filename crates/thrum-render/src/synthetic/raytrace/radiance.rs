//! Bindings lent to consumers and the common lighting record for either ray provider.
use super::program;
use crate::{
    binding,
    capabilities::RayProvider,
    device::PipelineDevice,
    lighting::lamps::HIT_LAMP_LANES,
    records::{RayHitConfig, RayHitRecord, RayNode, RayThing},
    resources::quality::{QualityInvalidation, QualityKnob, QualitySettings},
};

/// Read-only radiance-at-a-hit products lent to an asking contribution.
///
/// The contribution composes [`Self::SHADER_ENABLE`] at the top of its shader,
/// includes cloud-aware [`crate::atmosphere::EnvironmentProducts::shader_source`]
/// at group 0 (from [`crate::contribution::SceneSurface::environment_products_with_cloud`]
/// or [`crate::contribution::SceneSurface::environment_products_for_receiver`]),
/// appends [`Self::shader_source`] at a group index of its choice, and binds the
/// current frame's group from [`Self::group`] against [`Self::layout`].
#[derive(Clone, Debug)]
pub struct HitRadianceProducts {
    /// Bind group layout for the scene structure, hit table, normal pool and config uniform.
    pub layout: wgpu::BindGroupLayout,
    entries: Vec<wgpu::BindGroupLayoutEntry>,
    sun_optical_depth: bool,
    provider: RayProvider,
    group_handle: std::sync::Arc<std::sync::Mutex<Option<wgpu::BindGroup>>>,
}

impl HitRadianceProducts {
    /// WGSL extension directive that must appear at the top of any shader composing
    /// [`Self::shader_source`].
    pub const SHADER_ENABLE: &'static str = crate::shaders::RAY_QUERY_ENABLE;

    /// Entries of [`Self::layout`], for checking pipeline layouts against device limits.
    #[must_use]
    pub fn layout_entries(&self) -> &[wgpu::BindGroupLayoutEntry] {
        &self.entries
    }

    /// Current frame's bind group for [`Self::layout`], populated by the scene's
    /// structure build pass before any after-opaque pass records.
    #[must_use]
    pub fn group(&self) -> Option<wgpu::BindGroup> {
        self.group_handle.lock().ok()?.clone()
    }

    /// WGSL library defining `RayHitRadiance`, `ray_hit_origin_lift` and
    /// `ray_hit_radiance(origin, direction, reach)` bound at `@group(group)`.
    ///
    /// Expects cloud-aware [`crate::atmosphere::EnvironmentProducts`] at group 0
    /// (from [`crate::contribution::SceneSurface::environment_products_with_cloud`]
    /// or [`crate::contribution::SceneSurface::environment_products_for_receiver`])
    /// so `cloud_factor(world_point)` is in scope whenever the scene has a
    /// `sun_optical_depth` provider.
    #[must_use]
    pub fn shader_source(&self, group: u32) -> String {
        program::hit_radiance(group, self.sun_optical_depth)
    }

    pub(crate) fn provider(&self) -> RayProvider {
        self.provider
    }

    pub(crate) fn sun_optical_depth(&self) -> bool {
        self.sun_optical_depth
    }
}

pub(in crate::synthetic) struct HitRadianceState {
    pub(in crate::synthetic) settings: QualitySettings,
    pub(super) layout: wgpu::BindGroupLayout,
    entries: Vec<wgpu::BindGroupLayoutEntry>,
    pub(super) config: wgpu::Buffer,
    /// The lamps that light a hit, packed, and how many there are.
    pub(in crate::synthetic) lamps: ([[f32; 4]; HIT_LAMP_LANES], u32),
    /// Surface weather for outdoor bounced hits: `[snow_cover, wet, melt, 0.0]`.
    pub(in crate::synthetic) weather_surface: [f32; 4],
    sun_optical_depth: bool,
    provider: RayProvider,
    group_handle: std::sync::Arc<std::sync::Mutex<Option<wgpu::BindGroup>>>,
}

impl HitRadianceState {
    pub(in crate::synthetic) fn new(
        device: &PipelineDevice,
        queue: &wgpu::Queue,
        provider: RayProvider,
        sun_optical_depth: bool,
    ) -> Self {
        let settings = QualitySettings::new(vec![QualityKnob {
            name: "ray hit Sun shadow".into(),
            effect: "Trace a Sun shadow ray at each reflected hit (1 = on, 0 = off)",
            value: 1,
            range: 0..=1,
            invalidation: QualityInvalidation::None,
            governor_steps: None,
        }])
        .expect("valid ray hit Sun shadow control");
        let config = |visibility| binding::uniform(3, visibility, size_of::<RayHitConfig>() as u64);
        let entries = match provider {
            RayProvider::Hardware => {
                let visibility = wgpu::ShaderStages::FRAGMENT | wgpu::ShaderStages::COMPUTE;
                vec![
                    binding::acceleration_structure(0, visibility),
                    binding::storage(1, visibility, true, size_of::<RayHitRecord>() as u64),
                    binding::storage(2, visibility, true, size_of::<u32>() as u64),
                    config(visibility),
                ]
            }
            RayProvider::Compute => {
                let visibility = wgpu::ShaderStages::COMPUTE;
                vec![
                    binding::storage(0, visibility, true, size_of::<RayNode>() as u64),
                    binding::storage(1, visibility, true, size_of::<RayThing>() as u64),
                    binding::storage(
                        2,
                        visibility,
                        true,
                        crate::features::rays::structure::TRIANGLE_BYTES as u64,
                    ),
                    config(visibility),
                ]
            }
        };
        let layout = device
            .create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("ray hit radiance layout"),
                entries: &entries,
            })
            .into_raw();
        let config = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ray hit radiance config"),
            size: size_of::<RayHitConfig>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let initial = RayHitConfig {
            view_proj: glam::Mat4::IDENTITY.to_cols_array_2d(),
            flags: [1, 0, 0, 0],
            weather_surface: [0.0; 4],
            lamps: [[0.0; 4]; HIT_LAMP_LANES],
        };
        queue.write_buffer(&config, 0, bytemuck::bytes_of(&initial));
        Self {
            settings,
            layout,
            entries,
            config,
            lamps: ([[0.0; 4]; HIT_LAMP_LANES], 0),
            weather_surface: [0.0; 4],
            sun_optical_depth,
            provider,
            group_handle: std::sync::Arc::new(std::sync::Mutex::new(None)),
        }
    }

    pub(in crate::synthetic) fn trace_sun_shadow(&self) -> bool {
        self.settings.knobs()[0].value != 0
    }

    pub(super) fn publish_group(&self, group: &wgpu::BindGroup) {
        if let Ok(mut slot) = self.group_handle.lock() {
            *slot = Some(group.clone());
        }
    }

    pub(in crate::synthetic) fn products(&self) -> HitRadianceProducts {
        HitRadianceProducts {
            layout: self.layout.clone(),
            entries: self.entries.clone(),
            sun_optical_depth: self.sun_optical_depth,
            provider: self.provider,
            group_handle: std::sync::Arc::clone(&self.group_handle),
        }
    }
}

/// Send what every ray of this picture reads. `root` is the node that a shader's rays start from.
pub(super) fn write_config(
    queue: &wgpu::Queue,
    state: &HitRadianceState,
    view_proj: [[f32; 4]; 4],
    root: u32,
) {
    let config = RayHitConfig {
        view_proj,
        flags: [u32::from(state.trace_sun_shadow()), state.lamps.1, root, 0],
        weather_surface: state.weather_surface,
        lamps: state.lamps.0,
    };
    queue.write_buffer(&state.config, 0, bytemuck::bytes_of(&config));
}
