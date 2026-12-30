//! Indexed and mesh-stage selection from the capabilities of one surface.

use thrum_render::contribution::SceneSurface;

/// Selected cooked-mesh recording mechanism for this device generation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CookedDrawPath {
    /// Select the existing indexed path for the device.
    Auto,
    /// GPU meshlet cull and indirect drawing.
    Indirect,
    /// One core indexed draw per placement; no meshlet cull resources.
    Direct,
    /// GPU object-stage culling and mesh-stage drawing.
    MeshStages,
}

impl CookedDrawPath {
    pub(crate) fn resolve(self, surface: &SceneSurface<'_>) -> (Self, Option<String>) {
        let indexed = Self::select(surface.downlevel);
        let why = match self {
            Self::Auto => return (indexed, None),
            Self::Direct => return (Self::Direct, None),
            Self::Indirect if indexed == Self::Direct => Some("device lacks indirect execution"),
            Self::MeshStages
                if !surface
                    .features
                    .contains(wgpu::Features::EXPERIMENTAL_MESH_SHADER) =>
            {
                Some("device did not enable mesh-stages")
            }
            Self::MeshStages if surface.recipe != thrum_render::capabilities::Recipe::AppleTile => {
                Some("recipe is portable")
            }
            Self::Indirect | Self::MeshStages => None,
        };
        (indexed, why.map(str::to_owned))
    }

    /// Resolve indexed draws conservatively when the adapter facts are absent.
    #[must_use]
    pub fn select(flags: Option<wgpu::DownlevelFlags>) -> Self {
        if flags.is_some_and(|flags| flags.contains(wgpu::DownlevelFlags::INDIRECT_EXECUTION)) {
            Self::Indirect
        } else {
            Self::Direct
        }
    }
}
