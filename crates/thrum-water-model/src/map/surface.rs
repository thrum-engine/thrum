//! Compose one surface from the enabled layers at the selected map row.
use super::{Map, MapSample};
use crate::{Field, Surface, WaterError};
use thrum_sea_model::Sample;

impl Map {
    /// The wet surface's height for a camera sampling its incident light.
    ///
    /// # Errors
    /// Rejects nonfinite inputs or a nonconvergent wave field.
    pub fn wet_height(
        &self,
        field: &Field,
        point: [f64; 2],
        time: f64,
    ) -> Result<Option<f64>, WaterError> {
        if !time.is_finite() || point.iter().any(|v| !v.is_finite()) {
            return Err(WaterError::new("surface", "nonfinite point or time"));
        }
        let Some(map) = self.sample(point) else {
            return Ok(None);
        };
        if self.surf.is_some() || self.flow.is_some() || self.rain.is_some() {
            let surface = self.surface_on_row(field, point, time, map)?;
            return Ok(surface.wet.then_some(surface.sample.height));
        }
        let (limited, _) = self.limited(field, point, map);
        let mut height = map.row.level;
        for (layer, gain) in field.layers.iter().zip(limited.gains) {
            height += layer
                .height(point, time, gain)
                .map_err(|_| WaterError::new("surface", "invalid or nonconvergent waves"))?;
        }
        Ok(map.bed.is_none_or(|bed| height > bed).then_some(height))
    }

    /// Evaluate the map and the wave field at a physical point and time.
    /// # Errors
    /// Rejects nonfinite input or a nonconvergent sea evaluator.
    pub fn surface(
        &self,
        field: &Field,
        point: [f64; 2],
        time: f64,
    ) -> Result<Surface, WaterError> {
        if !time.is_finite() || point.iter().any(|v| !v.is_finite()) {
            return Err(WaterError::new("surface", "nonfinite point or time"));
        }
        self.sample(point).map_or(Ok(Surface::default()), |map| {
            self.surface_on_row(field, point, time, map)
        })
    }

    /// Evaluate a supplied map row; the same path serves both sides of chart ends.
    /// # Errors
    /// Propagates invalid time, point or nonconvergent waves.
    pub fn surface_on_row(
        &self,
        field: &Field,
        point: [f64; 2],
        time: f64,
        map: MapSample,
    ) -> Result<Surface, WaterError> {
        if let Some(surf) = &self.surf
            && map.bed.is_some()
        {
            let mut out = surf.surface(self, field, point, time, map)?;
            self.add_rain(field, point, time, map, &mut out.sample);
            return Ok(out);
        }
        self.plain_surface_on_row(field, point, time, map)
    }

    fn plain_surface_on_row(
        &self,
        field: &Field,
        point: [f64; 2],
        time: f64,
        map: MapSample,
    ) -> Result<Surface, WaterError> {
        let (limited, flow) = self.limited(field, point, map);
        let gains = limited.gains;
        let mut sample = Sample {
            height: map.row.level,
            slope: self.level_slope(map.body, point),
            velocity: [map.row.current[0], 0.0, map.row.current[1]],
            ..Sample::default()
        };
        for (i, layer) in field.layers.iter().enumerate() {
            let wave = layer
                .scaled(gains[i])
                .and_then(|l| l.evaluate(point, time))
                .map_err(|_| WaterError::new("surface", "invalid or nonconvergent waves"))?;
            sample.height += wave.height;
            sample.height_dt += wave.height_dt;
            for (a, b) in sample.slope.iter_mut().zip(wave.slope) {
                *a += b;
            }
            for (a, b) in sample.velocity.iter_mut().zip(wave.velocity) {
                *a += b;
            }
        }
        self.add_flow(flow, point, time, &mut sample);
        self.add_rain(field, point, time, map, &mut sample);
        Ok(Surface {
            body: Some(map.body),
            sample,
            depth: map.depth,
            current: map.row.current,
            wet: map.bed.is_none_or(|bed| sample.height > bed),
        })
    }
}
