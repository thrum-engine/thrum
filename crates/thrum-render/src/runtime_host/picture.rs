//! The parts of a 3D picture that a tool can ask about one at a time.

use crate::synthetic::{PreparedSynthetic, SyntheticScene};
#[cfg(not(target_arch = "wasm32"))]
pub(crate) mod changes;
use crate::capabilities::{AmbientOcclusionRequest, GlobalIlluminationRequest, ReflectionsRequest};

/// A part of a 3D picture that can be left out of a running scene.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PicturePart {
    /// Shadows of the Sun.
    SunShadows,
    /// Darkening where surfaces meet.
    ContactShading,
    /// Light bounced from lit surfaces.
    BouncedLight,
    /// Reflections of what the camera sees.
    Reflections,
    /// Shadows of local lights.
    LampShadows,
    /// Glow around bright pixels.
    Bloom,
}

impl PicturePart {
    /// Every part, in the order a tool reports them.
    pub const ALL: [Self; 6] = [
        Self::SunShadows,
        Self::ContactShading,
        Self::BouncedLight,
        Self::Reflections,
        Self::LampShadows,
        Self::Bloom,
    ];

    /// The part's plain name, as [`crate::look::LookPart`] writes it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::SunShadows => "Sun shadows",
            Self::ContactShading => "contact shading",
            Self::BouncedLight => "bounced light",
            Self::Reflections => "reflections",
            Self::LampShadows => "lamp shadows",
            Self::Bloom => "bloom",
        }
    }
}

impl PicturePart {
    pub(crate) fn drawn(
        self,
        recipe: &SyntheticScene,
        renderer: &PreparedSynthetic,
    ) -> Result<(), &'static str> {
        let (asked, drawn) = match self {
            PicturePart::SunShadows => (recipe.sun_shadows, true),
            PicturePart::ContactShading => (
                recipe.ambient_occlusion != AmbientOcclusionRequest::Off,
                renderer.ambient_occlusion_selection().method.is_some(),
            ),
            PicturePart::BouncedLight => (
                recipe.global_illumination != GlobalIlluminationRequest::Off,
                renderer.global_illumination_selection().method.is_some(),
            ),
            PicturePart::Reflections => (
                recipe.reflections != ReflectionsRequest::Off,
                renderer.reflections_selection().method.is_some(),
            ),
            PicturePart::LampShadows => (
                recipe.lamp_shadows,
                renderer.shadow_selection().lamps.is_some(),
            ),
            PicturePart::Bloom => (renderer.camera_chain_selection().bloom, true),
        };
        match (asked, drawn) {
            (true, true) => Ok(()),
            (true, false) => Err("the scene asks for it and this device cannot draw it"),
            (false, _) => Err("the scene does not ask for it"),
        }
    }
}
