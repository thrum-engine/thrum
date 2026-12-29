//! Descriptions of camera cadence and the physical targets a shell offers.

/// One selected surface and its current nonzero pixel extent.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SurfaceProfile {
    /// Pipeline target format, selected from the surface capabilities.
    pub format: wgpu::TextureFormat,
    /// Physical surface pixel extent, updated on resize.
    pub extent: [u32; 2],
}

/// Load-time selection of the prepared scene half.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SceneKind {
    /// The default camera, lighting and opaque renderer.
    #[default]
    ThreeD,
    /// Sprites at the output pixel extent, with fixed exposure.
    TwoD,
}

/// An acquired texture view supplied by the platform's single surface owner.
/// The platform calls `present` only when `DriveReport::surface_presented` is true.
pub struct SurfaceOutput<'a> {
    /// View of the exact acquired surface texture.
    pub view: &'a wgpu::TextureView,
    /// Its configured physical pixel extent.
    pub extent: [u32; 2],
}

/// Internal scene resolution and optional surface selected by the platform.
#[derive(Clone, Copy, Debug)]
pub struct FrameConfig {
    /// Scene/shadow-independent render extent; output may have another size.
    pub render_extent: [u32; 2],
    /// Current presentation target, absent for headless frames.
    pub surface: Option<SurfaceProfile>,
}

impl FrameConfig {
    /// Render without a surface at the caller's explicit pixel extent.
    pub const fn offscreen(render_extent: [u32; 2]) -> Self {
        Self {
            render_extent,
            surface: None,
        }
    }
}

/// Reconstruction policy selected by a camera. Sparse cameras supersample each update
/// independently. A continuous camera can use its submitted temporal history.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TemporalMode {
    /// Accumulate consecutive submissions, cutting history at a gap.
    EveryFrame,
    /// Reconstruct the current picture without accumulating between updates.
    ThrottledSupersampled,
}

/// A whole-pixel destination in the shared window.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ViewPane {
    /// Top left pixel.
    pub origin: [u32; 2],
    /// Number of pixels on each axis.
    pub extent: [u32; 2],
}
