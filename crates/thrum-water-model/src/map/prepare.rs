//! Validate map declarations and build the initial flood and bank tables.
use super::{
    Body, BodyKind, Chart, End, Map, Profile, sills,
    spillway::{Channel, Spillway},
};
use crate::{Bed, HollowsProfile, WaterError};
use std::collections::VecDeque;
use std::sync::Arc;

impl Map {
    /// Validate declarations over their stage ranges and prepare initial connectivity.
    /// # Errors
    /// Names invalid inputs, overlapping kinds, escaping basins and uncontained charts.
    pub fn prepare(bed: Bed, bodies: Vec<Body>, profile: Profile) -> Result<Self, WaterError> {
        Self::prepare_with(bed, bodies, profile, HollowsProfile::default())
    }

    /// Prepare with explicit limits on hollows bodies.
    /// # Errors
    /// As [`Map::prepare`], and names a hollows body over the limits or one with a cell in
    /// another body's water or shore margin anywhere in that body's stage range.
    pub fn prepare_with(
        bed: Bed,
        bodies: Vec<Body>,
        profile: Profile,
        hollows_profile: HollowsProfile,
    ) -> Result<Self, WaterError> {
        Self::prepare_basins(bed, bodies, profile, hollows_profile, |_| Ok(())).map(|(map, ())| map)
    }

    /// Prepare a gauged lake and a bowl that fills and drains through a sill.
    /// Both seeds compete for cells in one flood. Advance the returned
    /// [Spillway] once per fixed tick after setting the source stage.
    /// # Errors
    /// As [Self::prepare]. Both basins must move, share a maximum level and
    /// have a resolved dividing ridge. The receiver must be one open bowl.
    pub fn prepare_with_spillway(
        bed: Bed,
        bodies: Vec<Body>,
        profile: Profile,
        source: usize,
        receiver: usize,
    ) -> Result<(Self, Arc<Spillway>), WaterError> {
        let (mut map, flow) =
            Self::prepare_basins(bed, bodies, profile, HollowsProfile::default(), |map| {
                Spillway::prepare(&map.bed, &map.bodies, &mut map.sills, source, receiver)
            })?;
        let flow = Arc::new(flow);
        map.spill = Some((Arc::clone(&flow), Arc::new(Channel::default())));
        Ok((map, flow))
    }

    fn prepare_basins<T>(
        bed: Bed,
        bodies: Vec<Body>,
        profile: Profile,
        hollows_profile: HollowsProfile,
        partition: impl FnOnce(&mut Self) -> Result<T, WaterError>,
    ) -> Result<(Self, T), WaterError> {
        if !profile.margin_height.is_finite()
            || profile.margin_height < 0.0
            || !profile.swash_ratio.is_finite()
            || profile.swash_ratio < 0.0
        {
            return Err(WaterError::new("profile", "invalid margin or swash ratio"));
        }
        let mut map = Self {
            bed: Arc::new(bed),
            bodies: bodies.into_iter().map(Arc::new).collect(),
            profile,
            surf: None,
            support: Vec::new(),
            bank_tick: None,
            sills: Vec::new(),
            lakes: None,
            spill: None,
            brink_banks: Vec::new(),
            brink_lips: Arc::new([]),
            clamped_stages: 0,
            generations: Vec::new(),
            hollows_profile,
            held_level_tables: 0,
            rain: None,
            flow: None,
            flow_enabled: true,
            rivers_enabled: true,
            rivers: Vec::new(),
            spring_stages: Vec::new(),
            sampled: Vec::new(),
            spatial_revision: 0,
            hollow_revision: 0,
            surface_bounds: Vec::new(),
        };
        map.generations = vec![0; map.bodies.len()];
        map.sampled = vec![None; map.bodies.len()];
        map.validate_inputs()?;
        map.prepare_brink_banks();
        map.sills.resize(map.bodies.len(), None);
        let prepared = partition(&mut map)?;
        for (body, table) in map.bodies.iter().zip(&mut map.sills) {
            if table.is_none() {
                *table = sills::prepare(&map.bed, &map.bodies, body);
            }
        }
        let stages: Vec<_> = map.bodies.iter().map(|b| b.stage.value).collect();
        for b in &mut map.bodies {
            Arc::make_mut(b).stage.value = b.stage.min;
        }
        let minimum_fills: Vec<_> = (0..map.bodies.len()).map(|id| map.flood(id)).collect();
        // At maximum stages all possible basin connectivity is included. Chart containment
        // is also tested at minima and maxima of each joined row, independently below.
        for b in &mut map.bodies {
            Arc::make_mut(b).stage.value = b.stage.max;
        }
        map.rebuild();
        map.validate_topology()?;
        map.validate_banks(&minimum_fills)?;
        map.validate_hollows()?;
        map.surface_bounds = map
            .support
            .iter()
            .map(|support| {
                let [[x, z], [end, bottom]] = support.bounds?;
                let width = map.bed.size[0];
                map.surface_bounds_for([z * width + x, (bottom - 1) * width + end - 1].into_iter())
            })
            .collect();
        for (b, s) in map.bodies.iter_mut().zip(stages) {
            Arc::make_mut(b).stage.value = s;
        }
        map.rebuild();
        Ok((map, prepared))
    }

    fn brink_above(&self, chart: &Chart, upper: usize, lower: usize) -> bool {
        chart.footprint[upper]
            && self.bed.heights[lower] < self.bed.heights[upper]
            && chart
                .ends
                .iter()
                .any(|end| end.is_brink() && end.distance(self.bed.point(upper)) <= 1e-8)
    }

    fn prepare_brink_banks(&mut self) {
        let mut banks = vec![Vec::new(); self.bodies.len()];
        let mut lips = Vec::new();
        for b in &self.bodies {
            let BodyKind::Chart(upper) = &b.kind else {
                continue;
            };
            if !upper.ends.iter().any(End::is_brink) {
                continue;
            }
            for (i, &inside) in upper.footprint.iter().enumerate() {
                if !inside {
                    continue;
                }
                for j in self.bed.neighbours(i) {
                    if upper.footprint[j] || !self.brink_above(upper, i, j) {
                        continue;
                    }
                    lips.push(i);
                    for (id, b) in self.bodies.iter().enumerate() {
                        if matches!(&b.kind, BodyKind::Chart(lower) if lower.footprint[j]) {
                            banks[id].push(i);
                        }
                    }
                }
            }
        }
        self.brink_banks = banks
            .into_iter()
            .map(|mut indices| {
                indices.sort_unstable();
                indices.dedup();
                indices.into()
            })
            .collect();
        lips.sort_unstable();
        lips.dedup();
        self.brink_lips = lips.into();
    }

    /// Every chart's banks hold its water over the stage ranges, as preparation checks them.
    pub(super) fn check_banks(&mut self) -> Result<(), WaterError> {
        let stages: Vec<_> = self.bodies.iter().map(|b| b.stage.value).collect();
        for b in &mut self.bodies {
            Arc::make_mut(b).stage.value = b.stage.min;
        }
        let minimum_fills: Vec<_> = (0..self.bodies.len()).map(|id| self.flood(id)).collect();
        for b in &mut self.bodies {
            Arc::make_mut(b).stage.value = b.stage.max;
        }
        self.rebuild();
        let held = self.validate_banks(&minimum_fills);
        for (b, s) in self.bodies.iter_mut().zip(stages) {
            Arc::make_mut(b).stage.value = s;
        }
        self.rebuild();
        held
    }

    fn validate_inputs(&self) -> Result<(), WaterError> {
        for (id, b) in self.bodies.iter().enumerate() {
            let fail = |reason| WaterError::new(&b.name, reason);
            if b.name.is_empty() || self.bodies[..id].iter().any(|a| a.name == b.name) {
                return Err(fail("duplicate or empty name"));
            }
            if [b.level, b.stage.min, b.stage.max, b.stage.value]
                .iter()
                .any(|v| !v.is_finite())
                || !b.fetch.is_finite()
                || b.fetch <= 0.0
                || b.stage.min > b.stage.max
                || !(b.stage.min..=b.stage.max).contains(&b.stage.value)
                || b.gains
                    .iter()
                    .any(|v| !v.is_finite() || !(0.0..=1.0).contains(v))
            {
                return Err(fail("invalid level, stage or gains"));
            }
            match &b.kind {
                BodyKind::Basin { seed } if self.bed.weights(*seed).is_none() => {
                    return Err(fail("seed outside bed"));
                }
                BodyKind::Chart(c) => {
                    let joins = || c.ends.iter().filter(|e| !e.is_brink());
                    if joins().filter(|e| e.mouth).count() > 1
                        || joins().filter(|e| !e.mouth).count() > 1
                    {
                        return Err(fail("chart has multiple sources or mouths"));
                    }
                    let n = self.bed.heights.len();
                    if c.levels.len() != n
                        || c.currents.len() != n
                        || c.footprint.len() != n
                        || !c.footprint.iter().any(|&v| v)
                        || c.levels
                            .iter()
                            .chain(c.currents.iter().flatten())
                            .any(|v| !v.is_finite())
                    {
                        return Err(fail("invalid chart grid"));
                    }
                    for e in &c.ends {
                        if e.body < id && matches!(self.bodies[e.body].kind, BodyKind::Hollows(_)) {
                            return Err(fail("chart joins a hollows body"));
                        }
                        if (e.body >= id && !e.is_brink())
                            || !e.length.is_finite()
                            || e.length <= 0.0
                            || e.segment.iter().flatten().any(|v| !v.is_finite())
                            || (e.segment[0][0] - e.segment[1][0])
                                .hypot(e.segment[0][1] - e.segment[1][1])
                                < 1e-8
                        {
                            return Err(fail("invalid end or cyclic join"));
                        }
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn validate_topology(&mut self) -> Result<(), WaterError> {
        let wets: Vec<_> = (0..self.bodies.len()).map(|id| self.flood(id)).collect();
        let sea_reach: Vec<_> = self
            .bodies
            .iter()
            .enumerate()
            .map(|(id, b)| {
                if matches!(b.kind, BodyKind::Sea) {
                    self.exterior_water(&wets[id], b.level + b.stage.value)
                } else {
                    vec![false; self.bed.heights.len()]
                }
            })
            .collect();
        for (id, b) in self.bodies.iter().enumerate() {
            let fail = |reason| WaterError::new(&b.name, reason);
            for j in 0..id {
                let overlap = match (&b.kind, &self.bodies[j].kind) {
                    (BodyKind::Chart(a), BodyKind::Chart(b)) => {
                        a.footprint.iter().zip(&b.footprint).any(|(&a, &b)| a && b)
                    }
                    _ => wets[id].iter().zip(&wets[j]).any(|(&a, &b)| a && b),
                };
                if std::mem::discriminant(&b.kind) == std::mem::discriminant(&self.bodies[j].kind)
                    && (matches!(b.kind, BodyKind::Sea) || overlap)
                {
                    return Err(fail("same-kind bodies overlap"));
                }
            }
            if matches!(b.kind, BodyKind::Basin { .. }) {
                if wets[id]
                    .iter()
                    .enumerate()
                    .any(|(i, &w)| w && self.bed.edge(i))
                {
                    return Err(fail("basin reaches bed edge"));
                }
                for (i, &wet) in wets[id].iter().enumerate() {
                    if !wet {
                        continue;
                    }
                    // A connected path to sea below its maximum tide is a spill.
                    if self
                        .bodies
                        .iter()
                        .enumerate()
                        .any(|(j, s)| matches!(s.kind, BodyKind::Sea) && sea_reach[j][i])
                    {
                        return Err(fail("basin reaches sea"));
                    }
                    for j in self.bed.neighbours(i) {
                        for other in &self.bodies {
                            if let BodyKind::Chart(c) = &other.kind
                                && c.footprint[j]
                                && !self.brink_above(c, j, i)
                                && !c.ends.iter().any(|e| {
                                    e.body == id
                                        && e.distance(self.bed.point(j)) <= self.bed.spacing * 1.01
                                })
                            {
                                return Err(fail("basin reaches chart away from end"));
                            }
                        }
                    }
                }
            }
        }
        Ok(())
    }

    fn exterior_water(&self, wet: &[bool], level: f64) -> Vec<bool> {
        // A sealed basin may have its floor below sea level. Precedence owns that
        // column; a spill means connection to exterior sea, not merely low ground.
        let blocked = |i| {
            self.bodies
                .iter()
                .any(|b| matches!(&b.kind,BodyKind::Chart(c) if c.footprint[i]))
        };
        let mut reached = vec![false; wet.len()];
        let mut q = VecDeque::new();
        for (i, &w) in wet.iter().enumerate() {
            if w && self.bed.edge(i) && !blocked(i) {
                reached[i] = true;
                q.push_back(i);
            }
        }
        while let Some(i) = q.pop_front() {
            for (j, weights) in self.bed.connections(i) {
                if wet[j] && !reached[j] && !blocked(j) && self.bed.wet_reaches(i, weights, level) {
                    reached[j] = true;
                    q.push_back(j);
                }
            }
        }
        reached
    }

    fn validate_banks(&self, minimum_fills: &[Vec<bool>]) -> Result<(), WaterError> {
        for id in 0..self.bodies.len() {
            let BodyKind::Chart(c) = &self.bodies[id].kind else {
                continue;
            };
            for end in &c.ends {
                if end.is_brink() {
                    // A brink lies on the footprint's edge, where the ground drops away.
                    let on_edge = |i: usize| {
                        c.footprint[i]
                            && end.distance(self.bed.point(i)) <= 1e-8
                            && self.bed.neighbours(i).any(|j| {
                                !c.footprint[j] && self.bed.heights[j] < self.bed.heights[i]
                            })
                    };
                    if !(0..c.footprint.len()).any(on_edge) {
                        return Err(WaterError::new(
                            &self.bodies[id].name,
                            "brink misses footprint edge",
                        ));
                    }
                    continue;
                }
                let joined = &self.bodies[end.body];
                let mut edge_cells = 0;
                for (i, &inside) in c.footprint.iter().enumerate() {
                    if !inside || end.distance(self.bed.point(i)) > 1e-8 {
                        continue;
                    }
                    if !self.bed.neighbours(i).any(|j| !c.footprint[j]) {
                        return Err(WaterError::new(
                            &self.bodies[id].name,
                            "join is not on footprint edge",
                        ));
                    }
                    edge_cells += 1;
                    let level = match &joined.kind {
                        BodyKind::Chart(other) => other.levels[i] + joined.stage.min,
                        _ => joined.level + joined.stage.min,
                    };
                    if self.bed.heights[i] >= level {
                        return Err(WaterError::new(
                            &self.bodies[id].name,
                            "join sill stands above minimum stage",
                        ));
                    }
                    // One row cannot equal two different receivers simultaneously.
                    // Test the chart's lowest own stage against the receiving reach
                    // at its highest stage, not just today's mix.
                    let p = self.bed.point(i);
                    let own_min = c.levels[i] + self.bodies[id].stage.min;
                    if c.ends.iter().filter(|e| !e.is_brink()).any(|other| {
                        other.body != end.body
                            && (other.distance(p) <= 1e-8
                                || (other.mouth
                                    && own_min
                                        <= self.row(other.body, p).level
                                            + 0.175 * self.profile.margin_height))
                    }) {
                        return Err(WaterError::new(
                            &self.bodies[id].name,
                            "conflicting fully weighted joins",
                        ));
                    }
                }
                if edge_cells == 0 {
                    return Err(WaterError::new(
                        &self.bodies[id].name,
                        "join misses footprint edge",
                    ));
                }
            }
            for (i, &inside) in c.footprint.iter().enumerate() {
                if !inside {
                    continue;
                }
                if self.bed.edge(i) {
                    return Err(WaterError::new(
                        &self.bodies[id].name,
                        "chart reaches bed edge",
                    ));
                }
                for j in self.bed.neighbours(i).filter(|&j| !c.footprint[j]) {
                    let p = self.bed.point(i);
                    let own = c.levels[i] + self.bodies[id].stage.max;
                    // A raised source can lift a bank inside its blend even when
                    // the chart's own prepared level would remain contained.
                    let highest = own.max(self.row(id, p).level);
                    // The water leaves over a declared brink: the ground below drops away
                    // and is in no body.
                    let brink = c.ends.iter().any(|e| {
                        e.is_brink()
                            && e.distance(p) <= 1e-8
                            && self.bed.heights[j] < self.bed.heights[i]
                    });
                    let joined = brink
                        || self.brink_banks[id].binary_search(&j).is_ok()
                        || c.ends.iter().filter(|e| !e.is_brink()).any(|e| {
                            let b = &self.bodies[e.body];
                            let min = b.level + b.stage.min;
                            let wet = match &b.kind {
                                BodyKind::Sea => self.bed.heights[j] < min,
                                BodyKind::Basin { .. } => {
                                    // Max-stage connectivity must also have a wet sill at minimum stage.
                                    minimum_fills[e.body][j] && self.bed.heights[j] < min
                                }
                                BodyKind::Chart(other) => {
                                    other.footprint[j]
                                        && self.bed.heights[j] < other.levels[j] + b.stage.min
                                }
                                // Refused in validate_inputs: no water joins a hollows body.
                                BodyKind::Hollows(_) => false,
                            };
                            e.distance(p) <= 1e-8 && wet
                        });
                    if self.bed.heights[j] <= highest && !joined {
                        return Err(WaterError::new(
                            &self.bodies[id].name,
                            "chart bank does not contain water",
                        ));
                    }
                }
            }
        }
        Ok(())
    }
}
