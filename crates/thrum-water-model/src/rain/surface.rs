//! Apply the rain bands to the surface, using the same swash as the wave layers.
//! Ground films use this support so wet ground on a shore shares its edge.
use super::{RainBands, RainQuery, RateHistory};
use crate::{Field, Map, MapSample, WaterError};
use thrum_sea_model::Sample;

/// Where a body's waves reach at a point: still water and the shore its swash washes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Support {
    /// The body whose row the point takes.
    pub body: usize,
    /// Still depth: negative above the still waterline, infinite off the bed.
    pub depth: f64,
    /// The swash depth the body's waves give here.
    pub swash_depth: f64,
}

impl Support {
    /// Whether the point is inside the body's wave support: depth above minus the swash
    /// depth.
    pub fn inside(&self) -> bool {
        self.depth > -self.swash_depth
    }

    /// Height of the point above the support's edge, metres; none or less inside it.
    pub fn above(&self) -> f64 {
        -self.depth - self.swash_depth
    }
}

impl Map {
    /// A body's wave support at a point, from the same depth limit the surface reads.
    pub fn wave_support(&self, field: &Field, point: [f64; 2]) -> Option<Support> {
        let s = self.sample(point)?;
        let lim = self.limited(field, point, s).0;
        Some(Support {
            body: s.body,
            depth: s.depth,
            swash_depth: lim.swash_depth,
        })
    }
}

impl RainBands {
    fn gain(
        &self,
        map: &Map,
        variances: [f64; 4],
        point: [f64; 2],
        column: MapSample,
        height: impl FnOnce() -> f64,
    ) -> f64 {
        let response = if column.depth.is_infinite() {
            1.0
        } else {
            self.table.response(column.depth)
        };
        if response <= 0.0 {
            return 0.0;
        }
        let gain = self.exposure([point[0], column.row.level, point[1]]) * response;
        if gain <= 0.0 {
            return 0.0;
        }
        let swash = map
            .limited_with_variances(variances, point, column)
            .0
            .swash_depth;
        let cap = 0.6 * (column.depth + swash).max(0.0);
        let hs = height();
        if hs > 0.0 { gain.min(cap / hs) } else { gain }
    }
}

impl RainQuery<'_> {
    /// Shelter and depth gain at the station, with the tick's precomputed rain height.
    pub fn gain(&self, map: &Map, variances: [f64; 4], point: [f64; 2], column: MapSample) -> f64 {
        self.rain
            .gain(map, variances, point, column, || self.height)
    }
}

impl Map {
    /// Give the map rain bands and prepare their query footprints before the next tick.
    /// With none, every answer is what it was without rain.
    pub fn set_rain(&mut self, rain: Option<RainBands>) {
        if let Some(bands) = &rain {
            bands.footprints();
        }
        self.rain = rain;
    }

    /// The map's rain bands.
    pub fn rain(&self) -> Option<&RainBands> {
        self.rain.as_ref()
    }

    /// Commit the rain's rate history with the tick.
    /// # Errors
    /// Refuses a map with no rain bands, and a history the bands refuse.
    pub fn set_rate_history(&mut self, history: RateHistory) -> Result<(), WaterError> {
        self.rain
            .as_mut()
            .ok_or(WaterError::new("rain bands", "the map has no rain bands"))?
            .set_history(history)
    }

    /// The rain gain at a point on a row: exposure at the water's surface times the depth
    /// response, within the depth limit a wave layer has. None with no rain bands.
    pub fn rain_gain(&self, field: &Field, point: [f64; 2], time: f64, map: MapSample) -> f64 {
        self.rain.as_ref().map_or(0.0, |_| {
            self.rain_gain_with_variances(field.variances(), point, time, map)
        })
    }

    /// Rain gain using precomputed wave variances.
    pub fn rain_gain_with_variances(
        &self,
        variances: [f64; 4],
        point: [f64; 2],
        time: f64,
        map: MapSample,
    ) -> f64 {
        let Some(rain) = &self.rain else {
            return 0.0;
        };
        rain.gain(self, variances, point, map, || {
            4.0 * rain.variance(time).sqrt()
        })
    }

    /// The squared slope the rain's drops below the cut add to the moments at a point.
    pub fn rain_moments(&self, field: &Field, point: [f64; 2], time: f64) -> f64 {
        let (Some(rain), Some(map)) = (&self.rain, self.sample(point)) else {
            return 0.0;
        };
        self.rain_gain(field, point, time, map).powi(2) * rain.moments(time)
    }

    /// Add the rain bands at their gain to a sample through the one sum.
    pub(crate) fn add_rain(
        &self,
        field: &Field,
        point: [f64; 2],
        time: f64,
        map: MapSample,
        sample: &mut Sample,
    ) {
        let Some(rain) = &self.rain else {
            return;
        };
        let gain = self.rain_gain(field, point, time, map);
        if gain <= 0.0 {
            return;
        }
        let current = map.row.current;
        let departure = std::array::from_fn(|axis| current[axis].mul_add(-time, point[axis]));
        let s = rain.sample(departure, time);
        sample.height += gain * s.height;
        sample.height_dt +=
            gain * (s.height_dt - (s.slope[0] * current[0] + s.slope[1] * current[1]));
        sample.velocity[1] += gain * s.height_dt;
        sample.slope[0] += gain * s.slope[0];
        sample.slope[1] += gain * s.slope[1];
    }
}
