//! Spatial output policy and the device declarations used to resolve it.

/// Requested or active spatial output mode for placed emitters.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum SpatialMode {
    /// Ordinary stereo equal-power panning.
    #[default]
    Stereo,
    /// Short-HRTF headphone spatialisation using listener right and forward.
    Headphones,
}

/// Reason an output owner declares headphone support unavailable at setup.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadphoneUnavailable {
    /// Output is not known to be headphones (for example speakers or an unconfirmed route).
    NotHeadphones,
    /// Platform or output does not support headphone spatialisation.
    UnsupportedOutput,
}

/// Headphone support declared by the output owner at setup.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeadphoneSupport {
    /// Headphone spatialisation is available.
    #[default]
    Available,
    /// Headphone spatialisation is unavailable for the named reason.
    Unavailable(HeadphoneUnavailable),
}

/// Why a headphone spatialisation request fell back to ordinary stereo.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HeadphoneFallback {
    /// The output owner declared headphone support unavailable at setup.
    Unavailable(HeadphoneUnavailable),
    /// Spatial headphone processing was not enabled in the mix configuration.
    Disabled,
}

/// Optional headphone spatialisation and Doppler motion settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SpatialConfig {
    /// Initial requested spatial output mode.
    pub mode: SpatialMode,
    /// Headphone support declared by the output owner at setup.
    pub headphones: HeadphoneSupport,
    /// Speed of sound in game units per second for Doppler, or None to disable Doppler.
    pub sound_speed: Option<f32>,
}

impl Default for SpatialConfig {
    fn default() -> Self {
        Self {
            mode: SpatialMode::Stereo,
            headphones: HeadphoneSupport::Available,
            sound_speed: Some(343.0),
        }
    }
}

impl SpatialConfig {
    pub(crate) fn valid(self) -> bool {
        self.sound_speed
            .is_none_or(|speed| speed.is_finite() && speed > 0.0)
    }

    pub(crate) fn resolve(
        self,
        requested: SpatialMode,
    ) -> (SpatialMode, Option<HeadphoneFallback>) {
        match requested {
            SpatialMode::Stereo => (SpatialMode::Stereo, None),
            SpatialMode::Headphones => match self.headphones {
                HeadphoneSupport::Available => (SpatialMode::Headphones, None),
                HeadphoneSupport::Unavailable(reason) => (
                    SpatialMode::Stereo,
                    Some(HeadphoneFallback::Unavailable(reason)),
                ),
            },
        }
    }
}
