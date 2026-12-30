//! Resolve the topmost world surface from a forward sheet.
//! Cull only where a vertex cannot reach the requested column.
use super::{
    SurfSheet,
    swash::{OUTER, contour_share, smooth, swash_fade},
};
use crate::{BodyKind, MapSample, Sheet, Surface, WaterError, WholeCut, cut, limit};

impl SurfSheet<'_> {
    /// Sample a column, including its highest point where the long waves overhang.
    /// # Errors
    /// Refuses a mismatched row, an invalid point or a surface solve failure.
    pub fn surface_on_row(&self, point: [f64; 2], row: MapSample) -> Result<Surface, WaterError> {
        self.surface_at(point, row, None)
    }

    /// Sample a column of this sheet using its prepared cut for overhanging crests.
    /// # Errors
    /// Refuses a mismatched row, an invalid point or a surface solve failure.
    pub fn surface_with_cut(
        &self,
        point: [f64; 2],
        row: MapSample,
        prepared: &WholeCut<'_, Self>,
    ) -> Result<Surface, WaterError> {
        if !prepared.is_for(self) {
            return Err(WaterError::new("surf", "cut belongs to another sheet"));
        }
        self.surface_at(point, row, Some(prepared))
    }

    fn surface_at(
        &self,
        point: [f64; 2],
        row: MapSample,
        prepared: Option<&WholeCut<'_, Self>>,
    ) -> Result<Surface, WaterError> {
        let SurfSheet {
            surf,
            map,
            field,
            time,
            body,
            ..
        } = *self;
        if row.body != body {
            return Err(WaterError::new("surf", "row belongs to another body"));
        }
        if !time.is_finite() || point.iter().any(|v| !v.is_finite()) {
            return Err(WaterError::new("surf", "nonfinite point or time"));
        }
        let (overall, throws) = self.throw_reach().at(point);
        let (rest, height) = if throws {
            let column = prepared
                .map_or_else(|| self.column(point, overall), |group| group.column(point))?;
            (column.rest, column.height)
        } else {
            let mut rest = point;
            let mut converged = false;
            for _ in 0..4096 {
                let forward = self.forward(rest);
                let next = std::array::from_fn(|a| point[a] - (forward.world[a] - rest[a]));
                let error = (next[0] - rest[0]).hypot(next[1] - rest[1]);
                rest = next;
                if error < 1e-11 {
                    converged = true;
                    break;
                }
            }
            if !converged {
                return Err(WaterError::new(
                    "surf",
                    "plain displacement did not converge",
                ));
            }
            (rest, self.forward(rest).height)
        };
        let mut sample = self.derivatives(rest);
        sample.height = height + row.row.level;
        for (a, b) in sample
            .slope
            .iter_mut()
            .zip(map.level_slope(row.body, point))
        {
            *a += b;
        }
        sample.velocity[0] += row.row.current[0];
        sample.velocity[2] += row.row.current[1];
        let (limited, flow) = map.limited(field, point, row);
        let mut gains = limited.gains;
        if row.row.gains[0] > 0.0 && field.variances()[0] > 0.0 {
            let weight = surf.short_wave_weight(map, point, row, limited.swash_depth, height);
            for gain in &mut gains[1..] {
                *gain *= weight;
            }
        }
        for (i, layer) in field.layers.iter().enumerate().skip(1) {
            let wave = layer
                .scaled(gains[i])
                .and_then(|l| l.evaluate(point, time))
                .map_err(|_| WaterError::new("surf", "invalid short waves"))?;
            sample.height += wave.height;
            sample.height_dt += wave.height_dt;
            for (a, b) in sample.slope.iter_mut().zip(wave.slope) {
                *a += b;
            }
            for (a, b) in sample.velocity.iter_mut().zip(wave.velocity) {
                *a += b;
            }
        }
        map.add_flow(flow, point, time, &mut sample);
        let mut surface = Surface {
            body: Some(row.body),
            sample,
            depth: row.depth,
            current: row.row.current,
            wet: row.bed.is_none_or(|bed| sample.height > bed),
        };
        map.add_rain(field, point, time, row, &mut surface.sample);
        Ok(surface)
    }
}

impl SurfSheet<'_> {
    fn column(&self, point: [f64; 2], overall: f64) -> Result<crate::Column, WaterError> {
        let profile = &self.surf.profile;
        if self.map.bodies.len() != 1
            || !matches!(
                self.map.bodies[0].kind,
                BodyKind::Sea | BodyKind::Basin { .. }
            )
        {
            return cut(self, point, profile.cut);
        }
        let row = self.map.row(self.body, point);
        let waves = &self.field.layers[0];
        let swash = limit(row, 0.0, self.variances, self.map.profile).swash_depth;
        let chop = waves.choppiness();
        let throw = self.surf.max_throw;
        // Sum |a| <= sqrt(2N) sigma. The very same amplitudes
        // enter the limiter in kinematics, so scale*sum |a| is
        // bounded even before evaluating shoaling, phase and lag.
        let count = waves
            .components()
            .iter()
            .filter(|c| c.amplitude != 0.0)
            .count();
        let scale = 0.15 * (2.0 * count as f64).sqrt();
        let bore = 0.5 * profile.breaker_ratio * profile.section.bore_index();
        let landing = |p| {
            let Some(bed) = self.map.bed.height(p) else {
                return (p, f64::INFINITY);
            };
            let depth = row.level - bed;
            if depth + swash <= 0.0 || row.gains[0] == 0.0 {
                return (p, 0.0);
            }
            let amplitude = scale * (depth + swash);
            // Above the bore index the section has zero throw.
            let pitching = amplitude.min(bore * depth.max(profile.lag_floor));
            let radius = amplitude * chop + pitching * throw * swash_fade(depth, swash);
            // The interval is centred on the transported point. Only
            // the part of the displacement left to the spectrum can vary.
            let (offset, weight) = self.incident.as_ref().map_or(([0.; 2], 0.), |incident| {
                let (q, weight, _) =
                    incident.sample::<false>(p, self.time, row, depth, self.survey(self.body, p));
                (incident.axis().map(|d| d * q[0] * weight), weight)
            });
            let outer = if depth < OUTER * swash
                && let Some((_, coverage)) = self.surf.contour(self.map, self.body, p, depth, swash)
            {
                1.0 - contour_share(smooth(coverage), depth, swash, weight)
            } else {
                1.0
            };
            (
                std::array::from_fn(|i| p[i] + outer * offset[i]),
                radius * (1.0 - weight) * outer,
            )
        };
        cut::projection::cut_projected(self, point, profile.cut, overall, landing)
    }
}

#[cfg(test)]
mod tests;
