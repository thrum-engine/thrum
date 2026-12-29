//! Checked exposure inputs and the policy uploaded with an observer.
//! A view owns these values independently of the GPU meter and its ping-pong buffers.
use crate::{
    error::RenderError,
    render_config::{DisplayOverlay, PRE_EXPOSURE, SdrToneMap},
    shader_constants::{
        DISPLAY_OVERLAY_SHIFT, EXPOSURE_FACES_SUN, EXPOSURE_INCIDENT, EXPOSURE_LOW_LIGHT,
    },
};

const METER_STORAGE_FLOOR: f32 = 1.0 / 32768.0;

pub(in crate::synthetic) fn checked_display_gain(exposure: f32) -> Result<f32, RenderError> {
    let inverse = 1.0 / exposure;
    let gain = exposure / PRE_EXPOSURE;
    if !exposure.is_finite()
        || exposure <= 0.0
        || !inverse.is_finite()
        || inverse <= 0.0
        || !gain.is_finite()
        || gain <= 0.0
    {
        return Err(RenderError::InvalidExposure);
    }
    Ok(gain)
}

/// Word 7 of the exposure policy and sample: the tone map in bits 0–7 and the
/// overlay in bits 8–15. With the overlay off the word equals the tone-map value.
pub(in crate::synthetic) fn display_selectors(
    tone_map: SdrToneMap,
    overlay: DisplayOverlay,
) -> u32 {
    tone_map as u32 | (overlay as u32) << DISPLAY_OVERLAY_SHIFT
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(in crate::synthetic) enum ExposurePolicy {
    Fixed {
        inverse: f32,
    },
    IncidentHorizontal {
        compensation_ev: f32,
        min_ev100: f32,
        max_ev100: f32,
        /// Render dim scenes below mid-grey, as an incompletely adapted eye sees them.
        low_light_key: bool,
        overcast: bool,
        /// Also read a surface that faces the Sun, which flat ground under-reads when it is low.
        faces_sun: bool,
        medium_factor: [f32; 3],
    },
}

impl ExposurePolicy {
    pub(in crate::synthetic) fn incident(
        compensation_ev: f32,
        min_ev100: f32,
        max_ev100: f32,
    ) -> Result<Self, RenderError> {
        if !compensation_ev.is_finite()
            || !(-24.0..=24.0).contains(&compensation_ev)
            || !min_ev100.is_finite()
            || !max_ev100.is_finite()
            || min_ev100 > max_ev100
            || !(-48.0..=48.0).contains(&min_ev100)
            || !(-48.0..=48.0).contains(&max_ev100)
        {
            return Err(RenderError::InvalidExposure);
        }
        Ok(Self::IncidentHorizontal {
            compensation_ev,
            min_ev100,
            max_ev100,
            low_light_key: false,
            overcast: false,
            faces_sun: false,
            medium_factor: [1.0; 3],
        })
    }

    pub(in crate::synthetic) fn pack(
        self,
        fallback_inverse: f32,
        atmosphere: bool,
        tone_map: SdrToneMap,
        overlay: DisplayOverlay,
        forced_storage_scale: Option<f32>,
    ) -> [u8; size_of::<crate::records::Policy>()] {
        let (inverse, compensation, min, max, mode, factor, storage_floor) = match self {
            Self::Fixed { inverse } => (inverse, 0.0, 0.0, 0.0, 0, [1.0; 3], PRE_EXPOSURE),
            Self::IncidentHorizontal {
                compensation_ev,
                min_ev100,
                max_ev100,
                low_light_key,
                faces_sun,
                medium_factor,
                ..
            } => (
                fallback_inverse,
                compensation_ev,
                min_ev100,
                max_ev100,
                (if low_light_key {
                    EXPOSURE_LOW_LIGHT
                } else {
                    EXPOSURE_INCIDENT
                }) | if faces_sun { EXPOSURE_FACES_SUN } else { 0 },
                medium_factor,
                METER_STORAGE_FLOOR,
            ),
        };
        bytemuck::cast(crate::records::Policy {
            inverse_compensation_min_max: [inverse, compensation, min, max],
            mode,
            // A negative value is reserved for the labelled storage-scale proof.
            pre_exposure: forced_storage_scale.map_or(PRE_EXPOSURE, |scale| -scale),
            atmosphere: match (atmosphere, self) {
                (false, _) => 0,
                (true, Self::IncidentHorizontal { overcast: true, .. }) => 2,
                (true, _) => 1,
            },
            display_selectors: display_selectors(tone_map, overlay),
            medium_factor: factor,
            meter_storage_floor: storage_floor,
        })
    }
}
