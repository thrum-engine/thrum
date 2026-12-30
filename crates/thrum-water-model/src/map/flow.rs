//! Apply the river and flow-band switches before limiting a row's gains.
use super::{BodyKind, Map, MapSample};
use crate::flow::limit_with_flow;
use crate::{Field, FlowBands, Limited, limit};
use thrum_sea_model::Sample;

impl Map {
    /// Name the flow bands in the map's profile, or take them away. With none, every answer of
    /// the map is what it was, to the bit.
    pub fn set_flow_bands(&mut self, bands: Option<FlowBands>) {
        self.flow = bands;
    }

    /// The map's flow bands.
    pub fn flow_bands(&self) -> Option<&FlowBands> {
        self.flow.as_ref()
    }

    /// Enable or disable the flow bands at runtime without rebuilding the map.
    pub fn set_flow_bands_enabled(&mut self, enabled: bool) {
        if self.flow_enabled != enabled {
            self.flow_enabled = enabled;
            self.spatial_revision = self.spatial_revision.wrapping_add(1);
        }
    }

    /// Whether the flow bands are currently active.
    pub fn flow_bands_enabled(&self) -> bool {
        self.flow_enabled && self.flow.is_some()
    }

    /// Enable or disable the map's rivers at runtime without rebuilding the map.
    pub fn set_rivers_enabled(&mut self, enabled: bool) {
        if self.rivers_enabled != enabled {
            self.rivers_enabled = enabled;
            self.spatial_revision = self.spatial_revision.wrapping_add(1);
        }
    }

    /// Whether the map's rivers are currently active.
    pub fn rivers_enabled(&self) -> bool {
        self.rivers_enabled
    }

    /// A body's flow-band gains and loss at a point, joins included: a river chart's own mix
    /// toward each joined body's by the join's weight. Every body that is not a river's chart,
    /// and joins only such bodies, has none.
    pub fn flow(&self, body: usize, point: [f64; 2]) -> ([f64; 2], f64) {
        if !self.rivers_enabled {
            return ([0.0; 2], 0.0);
        }
        let BodyKind::Chart(c) = &self.bodies[body].kind else {
            return ([0.0; 2], 0.0);
        };
        let own = self.own_mixed(body, point).unwrap_or_default();
        let mut gains = own.gains;
        let mut loss = own.loss;
        let own_level = self.own_level(body, point);
        let mut total = 1.0;
        for end in c.ends.iter().filter(|e| !e.is_brink()) {
            let other_level = self.row(end.body, point).level;
            let weight = self.join_weight(end, point, own_level, other_level);
            let (g, l) = self.flow(end.body, point);
            if weight >= 1.0 {
                return (g, l);
            }
            let relative = weight / (1.0 - weight);
            total += relative;
            let w = relative / total;
            gains = std::array::from_fn(|k| gains[k] * (1.0 - w) + g[k] * w);
            loss = loss * (1.0 - w) + l * w;
        }
        (gains, loss)
    }

    /// A body's flow-band gains at a point.
    pub fn flow_gains(&self, body: usize, point: [f64; 2]) -> [f64; 2] {
        if !self.flow_enabled || !self.rivers_enabled {
            return [0.0; 2];
        }
        self.flow(body, point).0
    }

    /// The wind's layers' and the flow bands' depth-limited gains at a map sample. Without flow
    /// bands this is [`limit`] and no flow gain.
    pub(crate) fn limited(
        &self,
        field: &Field,
        point: [f64; 2],
        map: MapSample,
    ) -> (Limited, [f64; 2]) {
        self.limited_with_variances(field.variances(), point, map)
    }

    pub(crate) fn limited_with_variances(
        &self,
        variances: [f64; 4],
        point: [f64; 2],
        map: MapSample,
    ) -> (Limited, [f64; 2]) {
        let Some(bands) = self
            .flow
            .as_ref()
            .filter(|_| self.flow_enabled && self.rivers_enabled)
        else {
            return (limit(map.row, map.depth, variances, self.profile), [0.0; 2]);
        };
        limit_with_flow(
            map,
            variances,
            self.flow_gains(map.body, point),
            bands.variances(),
            self.profile,
        )
    }

    /// Depth-limited gains for wind and flow at a map sample, given wind-layer variances.
    pub fn layer_gains(
        &self,
        variances: [f64; 4],
        point: [f64; 2],
        map: MapSample,
    ) -> ([f64; 4], [f64; 2]) {
        let (wind, flow) = self.limited_with_variances(variances, point, map);
        (wind.gains, flow)
    }

    /// The flow bands' depth-limited gains at a point on a map sample; none without the bands.
    pub fn flow_band_gains(&self, field: &Field, point: [f64; 2], map: MapSample) -> [f64; 2] {
        self.limited(field, point, map).1
    }

    /// The squared slope the flow bands add to the surface's moments at a point: each band's
    /// slope variance at its depth-limited gain, as a cascade's.
    pub fn flow_moments(&self, field: &Field, point: [f64; 2]) -> f64 {
        let (Some(bands), Some(map)) = (&self.flow, self.sample(point)) else {
            return 0.0;
        };
        let g = self.flow_band_gains(field, point, map);
        let s = bands.slope_variances();
        g[0] * g[0] * s[0] + g[1] * g[1] * s[1]
    }

    /// Add the flow bands at their gains to a sample through the one sum.
    pub(crate) fn add_flow(
        &self,
        gains: [f64; 2],
        point: [f64; 2],
        time: f64,
        sample: &mut Sample,
    ) {
        let Some(bands) = &self.flow else {
            return;
        };
        for (b, &gain) in gains.iter().enumerate() {
            if gain <= 0.0 {
                continue;
            }
            let s = bands.sample(b, point, time);
            sample.height += gain * s.height;
            sample.height_dt += gain * s.height_dt;
            for (a, v) in sample.slope.iter_mut().zip(s.slope) {
                *a += gain * v;
            }
            for (a, v) in sample.velocity.iter_mut().zip(s.velocity) {
                *a += gain * v;
            }
        }
    }
}
