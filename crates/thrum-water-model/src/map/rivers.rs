//! Admit river declarations and stage changes across their gauge and bank ranges.
use super::{BodyKind, Map};
use crate::samples::bracket;
use crate::{Gauge, River, WaterError};

impl Map {
    /// Give the map a river's flow samples. Its charts must already be declared, each with its
    /// first sample's grids and a stage of zero; the gauge then moves every chart of the river.
    /// Returns the river's index.
    /// # Errors
    /// Refuses, naming the river, gauge levels that are not finite and rising, a gauge body that
    /// is not a sea or a basin or whose stage reaches outside the samples, a gauge chart that is
    /// not a chart, is one of the river's own, or whose level at a place outside its footprint
    /// or outside the samples is asked for, a stage outside them, a chart that is not a chart,
    /// already in a river, the gauge of an earlier river, staged, or whose declared grids are not
    /// its first sample's, grids of the wrong size or with nonfinite or negative values, wetting
    /// gauges outside their samples, and any sample whose banks do not hold its water.
    /// A refused river leaves the map and every answer it gives unchanged.
    pub fn add_river(&mut self, river: River) -> Result<usize, WaterError> {
        let fail = |reason| Err(WaterError::new(&river.name, reason));
        let g = &river.gauges;
        if river.name.is_empty()
            || g.is_empty()
            || g.iter().any(|v| !v.is_finite())
            || g.windows(2).any(|w| w[1] <= w[0])
        {
            return fail("gauge levels are not finite and rising");
        }
        let (lo, hi) = (g[0] - 1e-9, g[g.len() - 1] + 1e-9);
        match river.gauge {
            Gauge::Body(id) => {
                let Some(b) = self.bodies.get(id) else {
                    return fail("gauge body is unknown");
                };
                if matches!(b.kind, BodyKind::Chart(_)) {
                    return fail("gauge body is a chart, whose level needs a place");
                }
                if !matches!(b.kind, BodyKind::Sea | BodyKind::Basin { .. }) {
                    return fail("gauge body is not a sea or a basin");
                }
                if b.level + b.stage.min < lo || b.level + b.stage.max > hi {
                    return fail("gauge body's stage reaches outside the samples");
                }
            }
            Gauge::Chart { body, place } => {
                let Some(b) = self.bodies.get(body) else {
                    return fail("gauge chart is unknown");
                };
                let BodyKind::Chart(chart) = &b.kind else {
                    return fail("gauge chart is not a chart");
                };
                if river.charts.iter().any(|c| c.body == body) {
                    return fail("gauge chart is one of the river's own");
                }
                let inside = place.iter().all(|v| v.is_finite())
                    && self
                        .bed
                        .weights(place)
                        .is_some_and(|w| w.iter().all(|&(i, a)| a <= 1e-12 || chart.footprint[i]));
                if !inside {
                    return fail("gauge place is not in the gauge chart's footprint");
                }
                let [min, max] = self.chart_level_range(body, place);
                if min < lo || max > hi {
                    return fail("gauge chart's level reaches outside the samples");
                }
            }
            Gauge::Stage(s) => {
                if ![s.min, s.max, s.value].iter().all(|v| v.is_finite())
                    || s.min > s.max
                    || !(s.min..=s.max).contains(&s.value)
                    || s.min < lo
                    || s.max > hi
                {
                    return fail("river stage is invalid or outside the samples");
                }
            }
        }
        let n = self.bed.heights.len();
        if river.charts.is_empty() {
            return fail("river has no chart");
        }
        for (k, c) in river.charts.iter().enumerate() {
            let Some(body) = self.bodies.get(c.body) else {
                return fail("chart body is unknown");
            };
            let BodyKind::Chart(chart) = &body.kind else {
                return fail("chart body is not a chart");
            };
            if self.sampled[c.body].is_some() || river.charts[..k].iter().any(|o| o.body == c.body)
            {
                return fail("chart is already in a river");
            }
            // A gauge reads only what was in the map before its river, so no gauge reads itself.
            if self
                .rivers
                .iter()
                .any(|r| matches!(r.gauge, Gauge::Chart { body, .. } if body == c.body))
            {
                return fail("chart is the gauge of an earlier river");
            }
            if body.stage.min != 0.0 || body.stage.max != 0.0 {
                return fail("a river's chart has a stage");
            }
            if c.samples.len() != g.len() || c.wetting.len() != g.len() - 1 {
                return fail("chart's samples do not match the gauge levels");
            }
            for s in &c.samples {
                if s.levels.len() != n
                    || s.currents.len() != n
                    || s.loss.len() != n
                    || s.gains.len() != n
                    || s.levels
                        .iter()
                        .chain(s.currents.iter().flatten())
                        .any(|v| !v.is_finite())
                    || s.loss
                        .iter()
                        .chain(s.gains.iter().flatten())
                        .any(|v| !v.is_finite() || *v < 0.0)
                {
                    return fail("invalid sample grid");
                }
            }
            if chart.levels != c.samples[0].levels || chart.currents != c.samples[0].currents {
                return fail("chart's grids are not its first sample's");
            }
            for (k, w) in c.wetting.iter().enumerate() {
                if w.len() != n
                    || w.iter()
                        .flatten()
                        .any(|v| !v.is_finite() || *v < g[k] || *v > g[k + 1])
                {
                    return fail("invalid wetting gauges");
                }
            }
        }
        // Every sample's banks hold its water, by the rule the map prepared the first with.
        for k in 1..g.len() {
            self.put_sample(&river, k);
            let held = self.check_banks();
            self.put_sample(&river, 0);
            if let Err(e) = held {
                // The check left support built from the refused sample: a refused river
                // leaves the map answering exactly as before.
                self.rebuild();
                return Err(WaterError::new(&river.name, e.reason));
            }
        }
        let id = self.rivers.len();
        for (k, c) in river.charts.iter().enumerate() {
            if g.len() > 1
                && let BodyKind::Chart(chart) = &self.bodies[c.body].kind
            {
                // The surface mesh is prepared once, even for reaches that
                // have no support at the first sample. Wetting gates still
                // select the pixels within this coverage at display time.
                let footprint = chart
                    .footprint
                    .iter()
                    .enumerate()
                    .filter_map(|(i, &inside)| inside.then_some(i));
                if let Some([min, max]) = self.surface_bounds_for(footprint) {
                    let [lo, hi] = self.surface_bounds[c.body].unwrap_or([min, max]);
                    self.surface_bounds[c.body] = Some([
                        std::array::from_fn(|axis| lo[axis].min(min[axis])),
                        std::array::from_fn(|axis| hi[axis].max(max[axis])),
                    ]);
                }
            }
            self.sampled[c.body] = Some((id, k));
        }
        self.spring_stages.push(match river.gauge {
            Gauge::Stage(stage) => Some(stage),
            Gauge::Body(_) | Gauge::Chart { .. } => None,
        });
        self.rivers.push(std::sync::Arc::new(river));
        self.rebuild();
        Ok(id)
    }

    /// Set the declared levels of a river's charts to sample `k`'s.
    fn put_sample(&mut self, river: &River, k: usize) {
        for c in &river.charts {
            if let BodyKind::Chart(chart) =
                &mut std::sync::Arc::make_mut(&mut self.bodies[c.body]).kind
            {
                chart.levels.clone_from(&c.samples[k].levels);
            }
        }
    }

    /// Set a river's own stage, for a river fed by springs, counting range clamps.
    /// # Errors
    /// Refuses an unknown river, a river whose gauge is a body's level, and a nonfinite stage.
    pub fn set_gauge(&mut self, river: usize, value: f64) -> Result<(), WaterError> {
        let r = self
            .rivers
            .get(river)
            .ok_or_else(|| WaterError::new("gauge", "unknown river"))?;
        let Some(s) = &mut self.spring_stages[river] else {
            return Err(WaterError::new(
                &r.name,
                "the gauge follows its source body's level",
            ));
        };
        if !value.is_finite() {
            return Err(WaterError::new(&r.name, "nonfinite stage"));
        }
        let bounded = value.clamp(s.min, s.max);
        if value < s.min || value > s.max {
            self.clamped_stages += 1;
        }
        if bounded.to_bits() != s.value.to_bits() {
            s.value = bounded;
            self.refresh_gauge(river);
        }
        Ok(())
    }

    /// The lowest and highest values a river's gauge may take.
    fn gauge_range(&self, river: usize) -> [f64; 2] {
        match self.rivers[river].gauge {
            Gauge::Body(id) => {
                let b = &self.bodies[id];
                [b.level + b.stage.min, b.level + b.stage.max]
            }
            Gauge::Chart { body, place } => self.chart_level_range(body, place),
            Gauge::Stage(_) => {
                let s = self.spring_stages[river].expect("spring stage");
                [s.min, s.max]
            }
        }
    }

    /// The lowest and highest own levels a chart may take at a place on the bed: over its
    /// river's gauge range for a river's chart, else over its stage's range. A river chart's
    /// level is linear in the gauge between its samples' gauges and its cells' wetting gauges,
    /// so its extremes lie at those and at the range's ends.
    pub(crate) fn chart_level_range(&self, body: usize, place: [f64; 2]) -> [f64; 2] {
        let b = &self.bodies[body];
        let (BodyKind::Chart(chart), Some(w)) = (&b.kind, self.bed.weights(place)) else {
            return [b.level + b.stage.min, b.level + b.stage.max];
        };
        let Some((r, k)) = self.sampled[body] else {
            let grid: f64 = w.iter().map(|&(i, a)| chart.levels[i] * a).sum();
            return [grid + b.stage.min, grid + b.stage.max];
        };
        let river = &self.rivers[r];
        let c = &river.charts[k];
        let g = &river.gauges;
        let [lo, hi] = self.gauge_range(r);
        let (lo, hi) = (lo.max(g[0]), hi.min(g[g.len() - 1]).max(lo.max(g[0])));
        let knots = g.iter().copied().chain(
            c.wetting
                .iter()
                .flat_map(|cells| w.iter().filter_map(|&(i, _)| cells[i])),
        );
        let mut range = [f64::INFINITY, f64::NEG_INFINITY];
        for gauge in [lo, hi]
            .into_iter()
            .chain(knots.filter(|v| (lo..=hi).contains(v)))
        {
            let at = bracket(g, gauge);
            let level: f64 = w
                .iter()
                .map(|&(i, a)| c.cell(g, at, i, self.bed.heights[i]).level * a)
                .sum();
            range = [range[0].min(level), range[1].max(level)];
        }
        range
    }
}
