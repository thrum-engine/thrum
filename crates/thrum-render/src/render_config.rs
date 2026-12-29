//! Scene target formats, pipeline revision and exposure scale shared by renderer features.

pub(crate) mod display;
pub(crate) mod scale;
pub(crate) mod sprite;
pub(crate) use display::{DisplayOverlay, Reconstruction, SdrToneMap};
pub(crate) use scale::RenderScale;

/// Scene pipeline source revision.
pub const SYNTHETIC_REVISION: u64 = 21;
/// Portable reversed-Z opaque depth.
pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
/// Explicit shader sRGB encoding after exposure, tone and gamut mapping.
pub const OUTPUT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
pub(crate) const PRE_EXPOSURE: f32 = 1.0 / 1024.0;
pub(crate) const SCENE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

pub(crate) const MOTION_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rg16Float;
pub(crate) const REACTIVE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Unorm;

/// A global field owns every sample, while a receiver atlas can decline a point.
#[derive(Clone, Copy)]
pub(crate) enum FieldProgram {
    Global(&'static str),
    Receivers(&'static str),
}

/// The requested or resolved method of surface Sun visibility.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SunShadowMethod {
    /// Raster cascades and caster heights.
    #[default]
    Maps,
    /// Hard centre ray on the main view.
    Traced,
}

/// The method that finds what stands between a scene's lamps and its surfaces.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LampShadowMethod {
    /// Rays from the lamp through the scene's ray structure.
    Traced,
    /// What stands round the lamp, drawn on the faces of a cube.
    Drawn,
}

/// Preferred or resolved source of a scene's ambient occlusion.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum AmbientOcclusionMethod {
    /// Gather visibility from the main view's depth.
    ScreenSpace,
    /// Trace visibility against the scene's ray structure.
    Traced,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum Lighting {
    #[default]
    Clear,
    Overlay,
    OverlayAndHaze,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum ChartBindings {
    Uniform,
    Storage,
    /// The first so many records of the shared light records are storage as well.
    Lent(usize),
}

/// The producer, resolve banks and all receivers must agree on slice positions.
/// Coefficients may be present even on the clear atmosphere's grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DepthGrid {
    Quadratic,
    Logarithmic,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SunShadows {
    Disabled,
    Enabled,
}

impl From<bool> for SunShadows {
    fn from(enabled: bool) -> Self {
        if enabled {
            Self::Enabled
        } else {
            Self::Disabled
        }
    }
}

/// Main views use angular coverage in the distant cascade. A secondary view
/// has one local cascade and never reaches the distant-cascade operation.
/// Browser WebGPU uses scalar depth lookup and accumulation.
#[derive(Clone, Copy)]
pub(crate) enum MappedSunFilter {
    LocalGather,
    LocalScalar,
    WideGather,
    WideScalar,
    TerrainGather,
    TerrainScalar,
}

impl MappedSunFilter {
    pub(crate) fn for_main_view(backend: wgpu::Backend, terrain_aperture: bool) -> Self {
        match (backend == wgpu::Backend::BrowserWebGpu, terrain_aperture) {
            (false, false) => Self::WideGather,
            (true, false) => Self::WideScalar,
            (false, true) => Self::TerrainGather,
            (true, true) => Self::TerrainScalar,
        }
    }

    pub(crate) fn for_secondary_view(backend: wgpu::Backend) -> Self {
        if backend == wgpu::Backend::BrowserWebGpu {
            Self::LocalScalar
        } else {
            Self::LocalGather
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum CloudVariant {
    Absent,
    Sampled,
    Gpu,
    SampledGround,
    GpuGround,
}

#[derive(Clone, Copy)]
pub(crate) enum AtmosphereVariant {
    Absent,
    Clear,
    Shadowed,
    ViewVolume(DepthGrid),
}

impl AtmosphereVariant {
    pub(crate) fn new(present: bool, air_shadow: bool) -> Self {
        match (present, air_shadow) {
            (false, _) => Self::Absent,
            (true, false) => Self::Clear,
            (true, true) => Self::Shadowed,
        }
    }

    pub(crate) fn present(self) -> bool {
        !matches!(self, Self::Absent)
    }

    pub(crate) fn air_shadow(self) -> bool {
        matches!(self, Self::Shadowed)
    }
}

#[expect(
    clippy::struct_excessive_bools,
    reason = "shader variant flags mirror independent pipeline features"
)]
#[derive(Clone, Copy)]
pub(crate) struct SceneVariant {
    pub(crate) lighting: Lighting,
    pub(crate) charts: ChartBindings,
    pub(crate) atmosphere: AtmosphereVariant,
    pub(crate) cloud: CloudVariant,
    pub(crate) wetness: Option<FieldProgram>,
    pub(crate) sun_path: Option<&'static str>,
    pub(crate) shadows: SunShadows,
    pub(crate) mapped_sun: MappedSunFilter,
    pub(crate) sun: SunShadowMethod,
    pub(crate) lamps: Option<LampShadowMethod>,
    pub(crate) soft_sun: bool,
    pub(crate) occlusion: Option<AmbientOcclusionMethod>,
    /// LIGHTING's screen-space bounce, read by the light step.
    pub(crate) bounce: bool,
    /// LIGHTING's probe volume, replacing the environment's diffuse product in the light step.
    pub(crate) probes: bool,
    /// LIGHTING's thin translucent closure, composed only when a prepared material selects it.
    pub(crate) translucent: bool,
    /// LIGHTING's screen-space reflections, marched inside the forward light step.
    pub(crate) reflections: bool,
    /// Surfaces made by rule, asked for before the light step.
    pub(crate) laid: bool,
    pub(crate) view_sheet: bool,
    /// Rain wets every surface that it reaches.
    pub(crate) rain: bool,
}

/// The scene operations selected for a draw, independent of the spelling
/// and formatting of their WGSL. Draws in a mirror have their own recipe.
#[derive(Clone, Copy)]
pub struct SceneShaderConfig {
    pub(crate) recipe: SceneVariant,
    pub(crate) secondary: bool,
}

impl SceneShaderConfig {
    pub(crate) fn for_draw(mut recipe: SceneVariant, secondary: bool) -> Self {
        // A feature supplies its own material reader.
        recipe.laid = false;
        recipe.view_sheet = false;
        Self { recipe, secondary }
    }

    /// The local secondary view layout is in use.
    #[must_use]
    pub fn secondary(self) -> bool {
        self.secondary
    }
    /// Rays consume the geometric tangent plane from the vertex.
    #[must_use]
    pub fn traced_sun(self) -> bool {
        self.shadowed() && self.recipe.sun == SunShadowMethod::Traced
    }
    /// Sun visibility is enabled independently of a precipitation shelter.
    #[must_use]
    pub fn shadowed(self) -> bool {
        self.recipe.shadows == SunShadows::Enabled
    }
    /// The forward operation can sample falling precipitation.
    #[must_use]
    pub fn rain(self) -> bool {
        self.recipe.rain
    }
    /// Cloud optical depth modulates direct sunlight.
    #[must_use]
    pub fn clouds(self) -> bool {
        self.recipe.cloud.present()
    }
    /// Columns describe the transition from air into water.
    #[must_use]
    pub fn water_columns(self) -> bool {
        self.recipe.sun_path.is_some()
    }
    /// The lamp loop needs a receiver normal to look up lamp occlusion.
    #[must_use]
    pub fn lamp_shadows(self) -> bool {
        self.recipe.lamps.is_some()
    }
    /// Compile thin transmission for a contribution with translucent materials.
    #[must_use]
    pub fn with_transmission(mut self, enabled: bool) -> Self {
        self.recipe.translucent |= enabled;
        self
    }
    /// The same lighting for draws made before a wetness field is available.
    #[must_use]
    pub fn without_field(mut self) -> Self {
        self.recipe.wetness = None;
        self
    }
}

impl CloudVariant {
    pub(crate) fn present(self) -> bool {
        !matches!(self, Self::Absent)
    }

    pub(crate) fn gpu(self) -> bool {
        matches!(self, Self::Gpu | Self::GpuGround)
    }
    pub(crate) fn ground(self) -> bool {
        matches!(self, Self::SampledGround | Self::GpuGround)
    }

    /// The same field without its Ground band.
    pub(crate) fn without_ground(self) -> Self {
        match self {
            Self::SampledGround => Self::Sampled,
            Self::GpuGround => Self::Gpu,
            other => other,
        }
    }
}
