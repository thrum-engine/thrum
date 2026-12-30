//! Immutable facts captured once by the platform for one adapter generation.
//! Render preparation consumes this record; pass recording never probes a device.

mod context;
pub(crate) mod culling;
pub(crate) mod sprites;
pub use crate::device::DeviceGeneration;
pub use context::{
    DeviceContext, FIRST_DEVICE_GENERATION, RayProvider, RayStructureSelection, Reconstructor,
};
// A separate V1 checkout uses this older import path.
#[doc(hidden)]
pub use context::DeviceContext as DeviceCapabilities;
#[cfg(native_pinned_metal)]
pub mod metallib;

mod device;
mod hardware;
pub(crate) mod recipe;
#[cfg(target_os = "macos")]
pub use apple::drawable_extent;
pub use device::{
    DeviceProfile, DeviceRecipe, DeviceRestriction, DeviceWatch, OpenedDevice,
    PORTABLE_TEXTURE_COMPRESSION, PREFERRED_SDR_FORMAT, SurfaceConfigError, configure_surface,
    metal_instance, sdr_surface_config, sdr_surface_format,
};
#[cfg(not(target_arch = "wasm32"))]
pub use device::{configure_surface_once, retry_surface_configuration};
pub use hardware::{HardwareFeature, HardwareLaunchError, HardwareRequest, HardwareSelection};
pub use recipe::{Recipe, RecipeError};

pub use crate::render_config::display::CameraStage;
pub use crate::render_config::{AmbientOcclusionMethod, LampShadowMethod, SunShadowMethod};

/// A visible change made to fit the complete pipeline on this device.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum LightReduction {
    /// Drop the screen-space bounce.
    Bounce,
    /// Drop screen reflections.
    Reflections,
    /// Use the cloud optical-depth plane without the near-ground volume.
    GroundBand,
    /// Drop contact occlusion.
    AmbientOcclusion,
    /// Retain the water column map, with unit gain for the submerged Sun.
    Caustics,
    /// Drop the probe volume after all smaller options are exhausted.
    Probes,
}

/// Ambient occlusion requested at scene preparation.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum AmbientOcclusionRequest {
    /// Prepare no ambient occlusion.
    #[default]
    Off,
    /// Occlude within a positive finite radius.
    Radius {
        /// Maximum distance in metres.
        metres: f32,
        /// The method to use when admitted.
        preferred: AmbientOcclusionMethod,
    },
}

/// The ambient occlusion selection of the prepared scene.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct AmbientOcclusionSelection {
    /// The scene's original request.
    pub requested: AmbientOcclusionRequest,
    /// Admitted radius in metres.
    pub radius: Option<f32>,
    /// The method prepared by the renderer.
    pub method: Option<AmbientOcclusionMethod>,
    /// Admission reason when a traced preference resolves to screen-space.
    pub fallback: Option<RayStructureSelection>,
}

impl AmbientOcclusionSelection {
    pub(crate) fn resolve(
        requested: AmbientOcclusionRequest,
        admission: RayStructureSelection,
    ) -> Result<Self, crate::error::RenderError> {
        use AmbientOcclusionMethod::{ScreenSpace, Traced};
        let AmbientOcclusionRequest::Radius { metres, preferred } = requested else {
            return Ok(Self::default());
        };
        if !metres.is_finite() || metres <= 0.0 {
            return Err(crate::error::RenderError::InvalidLighting);
        }
        let fallback = (preferred == Traced && admission != RayStructureSelection::Enabled)
            .then_some(admission);
        Ok(Self {
            requested,
            radius: Some(metres),
            method: Some(if fallback.is_some() {
                ScreenSpace
            } else {
                preferred
            }),
            fallback,
        })
    }

    pub(crate) fn traced_radius(self) -> Option<f32> {
        self.radius
            .filter(|_| self.method == Some(AmbientOcclusionMethod::Traced))
    }

    pub(crate) fn screen_radius(self) -> Option<f32> {
        self.radius
            .filter(|_| self.method == Some(AmbientOcclusionMethod::ScreenSpace))
    }
}

/// Global illumination a scene asks for when it is prepared.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum GlobalIlluminationRequest {
    /// Prepare no bounced light.
    #[default]
    Off,
    /// Bounce light from what the main view sees, within a positive finite reach.
    Screen {
        /// Search distance in metres where the scene has no screen-space occlusion radius.
        reach: f32,
    },
    /// A probe volume lit by rays, with the screen-space bounce, within a positive finite reach.
    Probes {
        /// Search distance in metres of the screen-space bounce.
        reach: f32,
    },
}

/// The global illumination prepared for a scene.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlobalIlluminationMethod {
    /// The screen-space bounce inside the occlusion gather.
    Screen,
    /// The probe volume with the screen-space bounce.
    Probes,
}

/// Why a request resolved to other than it asked for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum GlobalIlluminationFallback {
    /// The scene's ray structure was not admitted, for the reason given, so a shader traces the
    /// probes' rays.
    RayStructure(RayStructureSelection),
    /// The scene has no sky, whose light the probes carry indoors.
    NoSky,
    /// The probe volume could not be made on this device.
    NotMade,
    /// The scene's other light fills every image that one pass of this device may read.
    NoImageLeft,
}

/// The global illumination selection of the prepared scene.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GlobalIlluminationSelection {
    /// The scene's original request.
    pub requested: GlobalIlluminationRequest,
    /// The admitted reach in metres.
    pub reach: Option<f32>,
    /// The method prepared by the renderer.
    pub method: Option<GlobalIlluminationMethod>,
    /// The ray provider lighting probes when `method == Some(GlobalIlluminationMethod::Probes)`.
    pub ray_provider: Option<RayProvider>,
    /// Whether the bounce of what the camera sees is drawn: all there is of
    /// [`GlobalIlluminationMethod::Screen`], and the tint of contacts beside the probes.
    pub screen_bounce: bool,
    /// Why the method or its rays are not what was asked for.
    pub fallback: Option<GlobalIlluminationFallback>,
}

impl GlobalIlluminationSelection {
    /// Resolve a request against the scene's ray admission. A shader traces the probes' rays where
    /// the hardware does not, unless `without` says why there can be no probes at all. Run once,
    /// before any candidate allocates; a reach that is not a positive finite distance is refused.
    pub(crate) fn resolve(
        requested: GlobalIlluminationRequest,
        admission: RayStructureSelection,
        without: Option<GlobalIlluminationFallback>,
    ) -> Result<Self, crate::error::RenderError> {
        let (reach, preferred) = match requested {
            GlobalIlluminationRequest::Off => return Ok(Self::default()),
            GlobalIlluminationRequest::Screen { reach } => {
                (reach, GlobalIlluminationMethod::Screen)
            }
            GlobalIlluminationRequest::Probes { reach } => {
                (reach, GlobalIlluminationMethod::Probes)
            }
        };
        if !reach.is_finite() || reach <= 0.0 {
            return Err(crate::error::RenderError::InvalidLighting);
        }
        let (method, ray_provider, fallback) = match (preferred, without) {
            (GlobalIlluminationMethod::Screen, _) => (preferred, None, None),
            (GlobalIlluminationMethod::Probes, Some(reason)) => {
                (GlobalIlluminationMethod::Screen, None, Some(reason))
            }
            (GlobalIlluminationMethod::Probes, None) => match admission {
                RayStructureSelection::Enabled => (preferred, Some(RayProvider::Hardware), None),
                reason => (
                    preferred,
                    Some(RayProvider::Compute),
                    Some(GlobalIlluminationFallback::RayStructure(reason)),
                ),
            },
        };
        Ok(Self {
            requested,
            reach: Some(reach),
            method: Some(method),
            ray_provider,
            screen_bounce: true,
            fallback,
        })
    }

    /// Leave out the bounce of what the camera sees, because the light step has no image left for
    /// it. Probes stay without it.
    pub(crate) fn give_way(&mut self) {
        self.screen_bounce = false;
        if self.method == Some(GlobalIlluminationMethod::Screen) {
            self.method = None;
            self.fallback = Some(GlobalIlluminationFallback::NoImageLeft);
        }
    }

    /// Whether the prepared scene runs the probe volume.
    pub(crate) fn probes(self) -> bool {
        self.method == Some(GlobalIlluminationMethod::Probes)
    }
}

/// Camera chain stages a scene asks for when it is prepared.
/// All stages are off by default; a scene with none declares no pass of the chain.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CameraChainRequest {
    /// Prepare HDR lens bloom after reconstruction.
    pub bloom: bool,
    /// Let an incident exposure follow the picture's own light under a roof and near lamps.
    pub eye: bool,
}

impl CameraChainRequest {
    /// Empty request: no camera chain stage is prepared.
    pub const NONE: Self = Self {
        bloom: false,
        eye: false,
    };

    /// Request bloom.
    #[must_use]
    pub const fn with_bloom(mut self) -> Self {
        self.bloom = true;
        self
    }

    /// Request an exposure that follows the picture as an eye does.
    #[must_use]
    pub const fn with_eye(mut self) -> Self {
        self.eye = true;
        self
    }

    /// Whether any stage is requested.
    #[must_use]
    pub const fn any(self) -> bool {
        self.first_stage().is_some()
    }

    /// Whether no stage is requested.
    #[must_use]
    pub const fn is_empty(self) -> bool {
        !self.any()
    }

    /// First requested stage, in chain order, if any.
    #[must_use]
    pub const fn first_stage(self) -> Option<CameraStage> {
        let Self { bloom, eye } = self;
        if bloom {
            Some(CameraStage::Bloom)
        } else if eye {
            Some(CameraStage::Eye)
        } else {
            None
        }
    }
}

/// Per-view camera effects values given with each picture.
/// All effects are off at their defaults.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CameraEffects {
    /// Bloom mix weight in `0.0..=1.0`. Zero leaves the picture unchanged.
    pub bloom_intensity: f32,
}

impl CameraEffects {
    /// Set bloom intensity after validating that it is finite and in `0.0..=1.0`.
    ///
    /// # Errors
    /// Refuses non-finite values or values outside `0.0..=1.0`.
    pub fn with_bloom_intensity(
        mut self,
        intensity: f32,
    ) -> Result<Self, crate::error::RenderError> {
        self.bloom_intensity = intensity;
        self.validate()?;
        Ok(self)
    }

    /// Check that all effect values are finite and within their valid ranges.
    ///
    /// # Errors
    /// Refuses non-finite or out-of-range values.
    pub fn validate(self) -> Result<(), crate::error::RenderError> {
        if !self.bloom_intensity.is_finite() || !(0.0..=1.0).contains(&self.bloom_intensity) {
            return Err(crate::error::RenderError::InvalidCameraEffects(
                "bloom intensity must be finite and in 0.0..=1.0",
            ));
        }
        Ok(())
    }

    /// Whether bloom has a non-zero intensity for this picture.
    #[must_use]
    pub fn bloom_active(self) -> bool {
        self.bloom_intensity > 0.0
    }
}

/// The camera chain selection resolved for a prepared scene before allocation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct CameraChainSelection {
    /// The scene's original request.
    pub requested: CameraChainRequest,
    /// Whether bloom is prepared for presented views.
    pub bloom: bool,
    /// Whether the exposure follows the picture.
    pub eye: bool,
}

impl CameraChainSelection {
    /// Resolve a camera chain request for a 3D scene before any candidate allocates.
    #[must_use]
    pub const fn resolve(requested: CameraChainRequest) -> Self {
        Self {
            requested,
            bloom: requested.bloom,
            eye: requested.eye,
        }
    }

    /// Whether any stage of the camera chain is prepared.
    #[must_use]
    pub const fn any(self) -> bool {
        self.bloom || self.eye
    }

    /// Validate per-picture camera effects against the stages prepared for the scene.
    ///
    /// # Errors
    /// Refuses invalid values or any active value for a stage the scene did not name.
    pub fn validate_effects(self, effects: CameraEffects) -> Result<(), crate::error::RenderError> {
        effects.validate()?;
        if effects.bloom_active() && !self.bloom {
            return Err(crate::error::RenderError::UnpreparedCameraStage(
                CameraStage::Bloom,
            ));
        }
        Ok(())
    }
}

/// Glossy reflections a scene asks for when it is prepared.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum ReflectionsRequest {
    /// Prepare no screen-space reflections.
    #[default]
    Off,
    /// Trace glossy reflections against the last submitted frame's colour and depth.
    Screen,
}

/// The reflections method prepared for a scene.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ReflectionsMethod {
    /// Screen-space reflections marched against the last submitted frame.
    Screen,
}

/// The reflections selection of the prepared scene.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ReflectionsSelection {
    /// The scene's original request.
    pub requested: ReflectionsRequest,
    /// The method prepared by the renderer. None where the scene asked for one and its other light
    /// fills every image that one pass of this device may read.
    pub method: Option<ReflectionsMethod>,
}

impl ReflectionsSelection {
    /// Resolve a reflections request before any candidate allocates.
    /// `Screen` resolves on every recipe.
    #[must_use]
    pub const fn resolve(requested: ReflectionsRequest) -> Self {
        match requested {
            ReflectionsRequest::Off => Self {
                requested,
                method: None,
            },
            ReflectionsRequest::Screen => Self {
                requested,
                method: Some(ReflectionsMethod::Screen),
            },
        }
    }

    /// Whether the scene asked for reflections and the light step had no image left for them.
    pub(crate) const fn gave_way(self) -> bool {
        matches!(self.requested, ReflectionsRequest::Screen) && self.method.is_none()
    }

    /// Whether the prepared scene runs screen-space reflections.
    #[must_use]
    pub(crate) const fn screen(self) -> bool {
        matches!(self.method, Some(ReflectionsMethod::Screen))
    }
}

/// Selection of the scene's direct-light shadow methods for one preparation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ShadowSelection {
    /// Requested Sun method.
    pub requested_sun: SunShadowMethod,
    /// Resolved Sun method.
    pub sun: SunShadowMethod,
    /// Requested lamp shadows.
    pub requested_lamps: bool,
    /// Resolved method for the lamps, or `None` where they shine through everything.
    pub lamps: Option<LampShadowMethod>,
    /// Shared refusal reason for any requested traced methods.
    pub fallback: Option<RayStructureSelection>,
}

impl ShadowSelection {
    pub(crate) fn resolve(
        sun: SunShadowMethod,
        lamps: bool,
        admission: RayStructureSelection,
    ) -> Self {
        let admitted = admission == RayStructureSelection::Enabled;
        Self {
            requested_sun: sun,
            sun: if admitted { sun } else { SunShadowMethod::Maps },
            requested_lamps: lamps,
            lamps: lamps.then_some(if admitted {
                LampShadowMethod::Traced
            } else {
                LampShadowMethod::Drawn
            }),
            fallback: (!admitted && (sun == SunShadowMethod::Traced || lamps)).then_some(admission),
        }
    }
}

/// Selection of the scene's radiance-at-a-hit operation for one preparation.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct HitRadianceSelection {
    /// Whether the scene or an attached contribution requested radiance at a hit.
    pub requested: bool,
    /// Whether the prepared scene provides radiance at a hit.
    pub enabled: bool,
    /// Refusal reason when requested and not enabled.
    pub fallback: Option<RayStructureSelection>,
}

impl HitRadianceSelection {
    pub(crate) fn resolve(requested: bool, admission: RayStructureSelection) -> Self {
        let admitted = admission == RayStructureSelection::Enabled;
        Self {
            requested,
            enabled: requested && admitted,
            fallback: (requested && !admitted).then_some(admission),
        }
    }
}
#[cfg(any(target_os = "macos", target_os = "ios"))]
pub(crate) mod apple;

#[cfg(test)]
mod ambient_occlusion_selection {
    use super::{
        AmbientOcclusionMethod::{ScreenSpace, Traced},
        AmbientOcclusionRequest::{Off, Radius},
        AmbientOcclusionSelection, RayStructureSelection,
    };

    #[test]
    fn resolves_one_method_at_the_requested_radius() {
        use RayStructureSelection::{
            Enabled, MissingRayQuery, NotRequested, PreparationFailed, UnsupportedContribution,
            UnsupportedRecipe,
        };
        for admission in [
            Enabled,
            MissingRayQuery,
            NotRequested,
            PreparationFailed,
            UnsupportedContribution,
            UnsupportedRecipe,
        ] {
            assert_eq!(
                AmbientOcclusionSelection::resolve(Off, admission).unwrap(),
                AmbientOcclusionSelection::default(),
            );
            for preferred in [ScreenSpace, Traced] {
                let request = Radius {
                    metres: 1.3,
                    preferred,
                };
                let result = AmbientOcclusionSelection::resolve(request, admission).unwrap();
                let fallback = preferred == Traced && admission != Enabled;
                assert_eq!(result.requested, request);
                assert_eq!(result.radius, Some(1.3));
                assert_eq!(
                    result.method,
                    Some(if fallback { ScreenSpace } else { preferred })
                );
                assert_eq!(result.fallback, fallback.then_some(admission));
                for metres in [0.0, -1.0, f32::NAN, f32::INFINITY] {
                    assert!(
                        AmbientOcclusionSelection::resolve(Radius { metres, preferred }, admission)
                            .is_err()
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod global_illumination_selection {
    use super::{
        GlobalIlluminationFallback,
        GlobalIlluminationMethod::Screen,
        GlobalIlluminationRequest::{Off, Probes},
        GlobalIlluminationSelection, RayStructureSelection,
    };
    use RayStructureSelection::{
        Enabled, MissingRayQuery, NotRequested, PreparationFailed, UnsupportedContribution,
        UnsupportedRecipe,
    };

    const ADMISSIONS: [RayStructureSelection; 6] = [
        Enabled,
        MissingRayQuery,
        NotRequested,
        PreparationFailed,
        UnsupportedContribution,
        UnsupportedRecipe,
    ];

    #[test]
    fn off_resolves_to_nothing_on_every_admission() {
        for admission in ADMISSIONS {
            assert_eq!(
                GlobalIlluminationSelection::resolve(Off, admission, None).unwrap(),
                GlobalIlluminationSelection::default()
            );
            assert!(!GlobalIlluminationSelection::default().screen_bounce);
        }
    }

    /// Apple's recipe with ray queries (`Enabled`), Apple's recipe without
    /// them and the portable recipe (`UnsupportedRecipe`, `MissingRayQuery`).
    #[test]
    fn screen_resolves_to_screen_on_both_mac_recipes_and_the_portable_recipe() {
        for admission in [Enabled, UnsupportedRecipe, MissingRayQuery, NotRequested] {
            let request = super::GlobalIlluminationRequest::Screen { reach: 1.5 };
            let selection = GlobalIlluminationSelection::resolve(request, admission, None).unwrap();
            assert_eq!(selection.requested, request);
            assert_eq!(selection.reach, Some(1.5));
            assert_eq!(selection.method, Some(Screen));
            assert_eq!(selection.fallback, None);
            assert!(selection.screen_bounce);
        }
    }

    #[test]
    fn a_shader_traces_the_probes_rays_where_the_hardware_is_not_admitted() {
        for admission in ADMISSIONS {
            let request = Probes { reach: 2.0 };
            let selection = GlobalIlluminationSelection::resolve(request, admission, None).unwrap();
            assert_eq!(selection.requested, request);
            assert_eq!(selection.reach, Some(2.0));
            assert!(selection.probes() && selection.screen_bounce);
            let (provider, fallback) = if admission == Enabled {
                (super::RayProvider::Hardware, None)
            } else {
                let reason = GlobalIlluminationFallback::RayStructure(admission);
                (super::RayProvider::Compute, Some(reason))
            };
            assert_eq!(selection.ray_provider, Some(provider));
            assert_eq!(selection.fallback, fallback);

            let why = Some(GlobalIlluminationFallback::NoSky);
            let mut without =
                GlobalIlluminationSelection::resolve(request, admission, why).unwrap();
            assert_eq!(without.method, Some(Screen));
            assert_eq!((without.ray_provider, without.fallback), (None, why));

            // The probes stay where there is no image for the bounce of what the camera sees.
            let mut selection = selection;
            selection.give_way();
            assert!(selection.probes() && !selection.screen_bounce);
            without.give_way();
            assert_eq!(without.method, None);
            assert_eq!(
                without.fallback,
                Some(GlobalIlluminationFallback::NoImageLeft)
            );
        }
    }

    #[test]
    fn a_reach_that_is_not_a_positive_finite_distance_is_refused() {
        for reach in [0.0, -1.0, f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            for request in [
                super::GlobalIlluminationRequest::Screen { reach },
                Probes { reach },
            ] {
                for admission in ADMISSIONS {
                    assert!(matches!(
                        GlobalIlluminationSelection::resolve(request, admission, None),
                        Err(crate::error::RenderError::InvalidLighting)
                    ));
                }
            }
        }
    }
}
