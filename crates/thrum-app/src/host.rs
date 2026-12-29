//! The device and display contract a game gives every shell before preparation.
//! Retain it when the initial game is consumed. A new generation changes the
//! device, not the game's hardware requirements.

use thrum_render::{
    capabilities::{
        DeviceContext, DeviceProfile, DeviceRecipe, DeviceRestriction, HardwareFeature,
        HardwareRequest, Recipe,
    },
    runtime::SceneKind,
};

/// Describe an application explicitly, including what happens on device loss.
/// There is no implicit opt-in or default scene kind.
#[derive(Clone, Debug)]
pub struct HostApp {
    /// The kind of camera the shell will present.
    pub scene: SceneKind,
    /// Optional and required hardware, in author order.
    pub hardware: Vec<HardwareRequest>,
    /// Prefer the tile path if any of these requests is resolved.
    pub prefer_apple_tile_with: Vec<HardwareFeature>,
    /// The game's output can use an extended-linear floating point surface.
    pub supports_edr: bool,
}

impl HostApp {
    /// Select the same hardware for an initial launch, retry or replacement.
    #[must_use]
    pub fn recipe<'a>(
        &'a self,
        profile: DeviceProfile,
        generation: u64,
        restriction: Option<&'a DeviceRestriction>,
        compressed_textures: bool,
    ) -> DeviceRecipe<'a> {
        DeviceRecipe {
            profile,
            generation,
            restriction,
            hardware: &self.hardware,
            compressed_textures,
        }
    }

    /// Apply the tile preference only once actual device support is known.
    #[must_use]
    pub fn resolve(&self, device: DeviceContext) -> DeviceContext {
        if self
            .prefer_apple_tile_with
            .iter()
            .any(|&feature| device.hardware_enabled(feature))
        {
            device.with_preferred_recipe(Recipe::AppleTile)
        } else {
            device
        }
    }

    /// Prefer a float surface when both the application and its output support it.
    #[must_use]
    pub fn format(&self, offered: &[wgpu::TextureFormat]) -> Option<wgpu::TextureFormat> {
        if self.supports_edr && offered.contains(&wgpu::TextureFormat::Rgba16Float) {
            Some(wgpu::TextureFormat::Rgba16Float)
        } else {
            thrum_render::capabilities::sdr_surface_format(offered)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_and_recovery_keep_the_same_requests_and_fallback() {
        use wgpu::TextureFormat::{Bgra8UnormSrgb as SDR, Rgba16Float as EDR};
        for scene in [SceneKind::ThreeD, SceneKind::TwoD] {
            for supports_edr in [false, true] {
                let app = HostApp {
                    scene,
                    supports_edr,
                    hardware: vec![HardwareRequest {
                        feature: HardwareFeature::RayQuery,
                        required: false,
                    }],
                    prefer_apple_tile_with: Vec::new(),
                };
                for generation in [1, 2, 4] {
                    let recipe = app.recipe(DeviceProfile::Native, generation, None, false);
                    assert_eq!(recipe.generation, generation);
                    assert_eq!(recipe.hardware, app.hardware);
                    assert_eq!(
                        app.format(&[SDR, EDR]),
                        Some(if supports_edr { EDR } else { SDR })
                    );
                    assert_eq!(app.format(&[SDR]), Some(SDR));
                    assert_eq!(app.format(&[]), None);
                }
            }
        }
    }
}
