//! What stands in the way of falling rain. The height map's layer has room for one more near view,
//! which looks along the drops at what stands still in the level.

use super::{
    FitInputs, FittedShadow, Mat4, Raster, RenderError, SHADOW_HEIGHT_SIZE, SHADOW_RAIN_SIZE,
    SHADOW_REFRACTED_SIZE, SIZE, SecondaryShadowCascade, ShadowBounds, ShadowPrepared, ShadowView,
    depth_axis, kept, light_rotation,
};
use crate::features::shadow::sun::SunLayerKey;
use crate::synthetic::rain::{Rain, Standing};

const _: () = assert!(SHADOW_REFRACTED_SIZE + SHADOW_RAIN_SIZE <= SIZE);
/// The near view's place is right of the height map, so this one lies below both.
const _: () = assert!(SHADOW_HEIGHT_SIZE <= SHADOW_REFRACTED_SIZE);
/// How far from the eye a roof keeps the ground dry, in metres. A texel is a hand wide.
const RADIUS: f32 = 32.0;
/// The least that a thing moves before it is drawn again, in metres, times the share of a texel that
/// shows.
const STEP: f32 = 1.0;

/// The rain that a scene can have.
#[derive(Clone, Copy, Debug)]
pub(in crate::synthetic) struct Rained {
    pub(in crate::synthetic) standing: Standing,
    pub(in crate::synthetic) now: Option<Rain>,
}

impl FitInputs {
    /// `casters` is round everything that is drawn, as for a map of the Sun.
    pub(super) fn fit_rained(
        &self,
        casters: Option<ShadowBounds>,
        samples: &mut crate::abi::light::WeatherFrame,
    ) -> Result<(), RenderError> {
        let Some(rain) = self.rain.and_then(|rained| rained.now) else {
            return Ok(());
        };
        let raster = Raster {
            size: SHADOW_RAIN_SIZE,
            ..Raster::cascade(0, RADIUS)
        };
        let toward = rain.toward();
        let axis = depth_axis(light_rotation(toward)).to_array();
        let along = casters.map(|casters| casters.depth_interval(axis));
        let fit = raster.fit(self.receivers.shelter.center, toward, along, self.store)?;
        samples.rain_view_proj = fit.matrix.to_cols_array_2d();
        samples.rain_metrics = fit.metrics(RADIUS, self.store);
        samples.rain_from = toward.extend(rain.dust).to_array();
        samples.rain_state = [rain.wet, rain.falling, rain.seconds, rain.temperature];
        samples.weather_surface = [rain.snow, rain.ice, rain.melt, rain.detail];
        samples.weather_wind = [rain.wind[0], rain.wind[1], rain.travel[0], rain.travel[1]];
        samples.weather_flash = rain.flash;
        Ok(())
    }
}

impl FittedShadow {
    pub(super) fn rain_view(&self) -> Option<ShadowView> {
        let standing = self.standing?;
        (self.weather.rain_metrics[0] > 0.0).then_some(ShadowView {
            light_view_proj: self.weather.rain_view_proj,
            minimum_cast_width: [0.0, 0.0, f32::from(u8::from(self.held)), 0.0],
            drawn_part: kept::Patch::WHOLE.corners(),
            standing: standing.lanes(),
        })
    }

    pub(super) fn rain_volume(&self) -> Option<SecondaryShadowCascade> {
        let view = self.rain_view()?;
        Some(SecondaryShadowCascade::for_layer(
            Mat4::from_cols_array_2d(&view.light_view_proj),
            SunLayerKey::Rain,
        ))
    }

    pub(super) fn rain_raster(&self) -> Option<kept::Raster> {
        let view = self.rain_view()?;
        Some(kept::Raster {
            matrix: Mat4::from_cols_array_2d(&view.light_view_proj),
            size: SHADOW_RAIN_SIZE,
            texel: STEP,
            least_width: 0.0,
            read: kept::Patch::WHOLE,
            standing: self.standing,
        })
    }
}

impl ShadowPrepared {
    /// Whether what stands in the rain can be drawn.
    pub(in crate::synthetic) fn has_rain(&self) -> bool {
        self.rained.is_some()
    }

    /// How many near views share the height map's layer. The rain's comes after the one under
    /// water, so there are two of them wherever it is.
    pub(in crate::synthetic) fn near_views(&self) -> u32 {
        if self.has_rain() {
            2
        } else {
            u32::from(self.has_refracted_view())
        }
    }
}
