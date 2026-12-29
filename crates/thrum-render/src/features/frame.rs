//! Camera, timing and light values lent to a contribution during recording.
use super::{
    effect::state::EffectTime,
    shadow::{LampsReached, layers::SunLayers, sun::SunCasterVolume},
};

/// Per-frame camera facts a contribution may need on the CPU (for example to cull).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ContributionFrame {
    /// Camera that owns this pass, its history and its audience.
    pub view_id: crate::history::RenderViewId,
    /// Source clock of this recording; captures are explicitly read-only.
    pub time: EffectTime,
    /// Resolved exposure side used by this frame's forward pass, also used to
    /// select [`crate::atmosphere::EnvironmentProducts::group`].
    pub exposure_side: usize,
    /// The atmosphere's sole sampled environment, absent for diagnostic and
    /// authored photometric lighting. Every callback receives the same sample.
    pub environment: Option<crate::atmosphere::EnvironmentFrame>,
    /// Column-major world-to-clip matrix of the frame being encoded. In 3D it
    /// uses jittered reverse-Z and the forward raster frustum, while motion uses
    /// the separately bound unjittered matrices. In 2D it is unjittered and maps
    /// world X and Y to the sprite view's output pixels.
    pub view_proj: [[f32; 4]; 4],
    /// The same world-to-clip projection without raster jitter.
    pub unjittered_view_proj: [[f32; 4]; 4],
    /// Main receiver influence before fitting caster depth, when Sun maps exist.
    pub sun_casters: Option<SunCasterVolume>,
    /// Main cascades, the shared height map and any refracted or rained view at ordinary upload.
    pub sun_layers: SunLayers<
        {
            (crate::shader_constants::SUN_CASCADE_COUNT
                * crate::shader_constants::SUN_OUTLINE_SAMPLES
                + 3) as usize
        },
    >,
    /// The lamps whose shadows are made for this frame.
    pub lamps: LampsReached,
    /// Pixel extent rasterized into the top-left of the scene attachments.
    pub render_extent: [u32; 2],
    /// Dynamic byte offset of the packed main view selected for this recording.
    pub view_uniform_offset: u32,
    /// Declared world-space camera position, without matrix inversion. In 2D
    /// this is the view centre in X and Y, with Z zero. In 3D a secondary camera
    /// must copy coordinates 0 and 2 exactly to stand on this camera's vertical.
    pub camera: [f32; 3],
    /// Device generation of the encoder.
    pub generation: u64,
    /// The scene restarts view history this frame (camera cut, replacement or device change):
    /// no geometry may claim valid motion history.
    pub history_reset: bool,
}

/// Graph passes a contribution needs, fixed for its lifetime.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ContributionPasses {
    /// Declare the `contribution upload` Copy pass.
    pub upload: bool,
    /// Declare the timed `contribution compute` pass.
    pub compute: bool,
}

/// A contribution's legacy drawing requirement, before its graph is prepared.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SceneDrawStage {
    /// Draw into the Sun's shadow cascades.
    Shadow,
    /// Draw into the forward opaque pass.
    Opaque,
}

/// Preparation context for an upload/simulate contribution in a 2D scene.
pub struct SpriteContributionSurface<'a> {
    /// Device site, capabilities, limits and generation for this scene.
    pub capabilities: &'a crate::capabilities::DeviceContext,
    /// The scene's queue. Contributions may stage writes and never submit.
    pub queue: &'a wgpu::Queue,
}
