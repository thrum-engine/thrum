mod incident;
pub(crate) mod profile;
mod projection;
mod swash;

use crate::{
    BedPyramid, BodyKind, Field, Map, MapSample, Sheet, SheetPoint, ShoreConfig, ShoreTransform,
    Source, WaterError, limit, shoaling,
};
use incident::Incident;
use profile::{Surf, SurfProfile};
use std::{
    collections::HashMap,
    f64::consts::{FRAC_PI_4, TAU},
};
use swash::{INNER, SWASH_C, contour_share, short_geometry_weight, smooth, swash_fade, wet_floor};
use thrum_sea_model::Sample;

/// Nearest shore-transform sector for a finite nonzero wave vector.
/// A vector on a boundary belongs to the sector in the increasing angle direction.
#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "wrapped angle yields an index in the eight prepared sectors"
)]
pub fn shore_sector([x, z]: [f64; 2]) -> u32 {
    let sectors = z.atan2(x).rem_euclid(TAU) / FRAC_PI_4;
    // The sea spectrum lies on sector boundaries. The addition covers
    // rounding in vector construction and atan2 on either target.
    ((sectors + 0.5 + 1e-12).floor() as u32) % 8
}

impl Map {
    /// The profile used to prepare the current surf capability.
    pub fn surf_profile(&self) -> Option<&SurfProfile> {
        self.surf.as_ref().map(|surf| &surf.profile)
    }

    /// The immutable shore transform prepared for a still body.
    pub fn shore_transform(&self, body: usize) -> Option<&ShoreTransform> {
        self.surf.as_ref()?.transforms.get(body)?.as_ref()
    }

    /// The immutable depth-bound hierarchy prepared for surf queries.
    pub fn surf_bed_pyramid(&self) -> Option<&BedPyramid> {
        self.surf.as_ref().map(|surf| &surf.pyramid)
    }

    /// Weight of short-wave geometry above a long-wave surface at the sampled point.
    /// A renderer can supply the variances of short waves stored in GPU textures.
    pub fn surf_short_wave_weight(
        &self,
        point: [f64; 2],
        row: MapSample,
        variances: [f64; 4],
        long_height: f64,
    ) -> f64 {
        let Some(surf) = &self.surf else { return 1.0 };
        if row.bed.is_none() || row.row.gains[0] == 0.0 || variances[0] == 0.0 {
            return 1.0;
        }
        let swash = limit(row.row, row.depth, variances, self.profile).swash_depth;
        surf.short_wave_weight(self, point, row, swash, long_height - row.row.level)
    }

    /// Forward long-wave sheet for content tools and conformance references.
    /// # Errors
    /// Refuses a disabled capability, unknown body or nonfinite time.
    pub fn surf_sheet<'a>(
        &'a self,
        field: &'a Field,
        body: usize,
        time: f64,
    ) -> Result<SurfSheet<'a>, WaterError> {
        if body >= self.bodies.len() || !time.is_finite() {
            return Err(WaterError::new("surf sheet", "invalid body or time"));
        }
        SurfSheet::from_map(self, field, body, time)
            .ok_or_else(|| WaterError::new("surf sheet", "surf is disabled"))
    }

    /// Prepare surf for every declared still body and stage range.
    /// Stage and forcing updates keep the prepared content.
    /// # Errors
    /// Rejects invalid controls, preserving the previous capability on failure.
    pub fn enable_surf(&mut self, profile: SurfProfile) -> Result<(), WaterError> {
        profile.validate()?;
        let joins = self.swash_joins();
        let transforms = self
            .bodies
            .iter()
            .enumerate()
            .map(|(id, b)| {
                if matches!(b.kind, BodyKind::Chart(_) | BodyKind::Hollows(_)) {
                    return Ok(None);
                }
                ShoreTransform::prepare_with_joins(
                    self.shore_bed(id),
                    ShoreConfig {
                        level: b.level,
                        stage: b.stage,
                        margin: self.profile.margin_height,
                        floor: profile.lag_floor,
                        fetch: b.fetch,
                        seed: if let BodyKind::Basin { seed } = b.kind {
                            Some(seed)
                        } else {
                            None
                        },
                        source: if matches!(b.kind, BodyKind::Basin { .. }) {
                            Source::Enclosed
                        } else {
                            Source::Water
                        },
                    },
                    &joins,
                )
                .map(Some)
            })
            .collect::<Result<Vec<_>, _>>()?;
        self.surf = Some(std::sync::Arc::new(Surf::new(
            profile, transforms, &self.bed,
        )));
        Ok(())
    }

    fn swash_joins(&self) -> Vec<bool> {
        let mut joins = Vec::new();
        for body in &self.bodies {
            if let BodyKind::Chart(chart) = &body.kind {
                joins.resize(self.bed.heights.len(), false);
                for (i, &inside) in chart.footprint.iter().enumerate() {
                    if inside {
                        joins[i] = true;
                        for j in self.bed.neighbours(i) {
                            joins[j] = true;
                        }
                    }
                }
            }
        }
        joins
    }

    fn shore_bed(&self, id: usize) -> crate::Bed {
        let mut bed = self.bed.as_ref().clone();
        let body = &self.bodies[id];
        if matches!(body.kind, BodyKind::Basin { .. }) {
            // Reuse the map's strict wet topology, including its chart barriers.
            // A long join must not make unrelated sea coast into basin sources.
            let wet = self.still_fill(id, body.stage.max);
            for (i, &owned) in wet.iter().enumerate() {
                let chart = self
                    .bodies
                    .iter()
                    .any(|b| matches!(&b.kind, BodyKind::Chart(c) if c.footprint[i]));
                if !owned && !chart && bed.heights[i] < body.level + body.stage.max {
                    bed.heights[i] = body.level + body.stage.max + self.profile.margin_height + 1.0;
                }
            }
        }
        // A still body's water stops at a chart. Continue its phase only through
        // the part of the chart that can blend toward it, over all declared stages.
        // In particular a basin must not become edge-fed through its outlet.
        for chart_body in &self.bodies {
            let BodyKind::Chart(chart) = &chart_body.kind else {
                continue;
            };
            let joined: Vec<_> = chart
                .footprint
                .iter()
                .enumerate()
                .map(|(i, &inside)| {
                    if !inside {
                        return false;
                    }
                    let point = bed.point(i);
                    chart.ends.iter().any(|end| {
                        end.body == id
                            && (end.distance(point) < end.length
                                || end.mouth
                                    && chart.levels[i] + chart_body.stage.min
                                        < body.level
                                            + body.stage.max
                                            + 0.175 * self.profile.margin_height
                                            + 0.25)
                    })
                })
                .collect();
            for (i, &inside) in chart.footprint.iter().enumerate() {
                if !inside {
                    continue;
                }
                // Bilinear reads and their gradient probes need finite corner
                // lags for the whole interval in which the join has weight.
                let padding = bed.connections(i).any(|(j, _)| joined[j]);
                if !joined[i] && !padding {
                    bed.heights[i] = body.level + body.stage.max + self.profile.margin_height + 1.0;
                }
            }
        }
        bed
    }
}

impl Surf {
    fn short_wave_weight(
        &self,
        map: &Map,
        point: [f64; 2],
        row: MapSample,
        swash: f64,
        height: f64,
    ) -> f64 {
        self.contour(map, row.body, point, row.depth, swash)
            .map_or(1.0, |(_, coverage)| {
                1.0 - smooth(coverage)
                    * (1.0 - short_geometry_weight(row.depth, swash, row.depth + height))
            })
    }

    fn contour(
        &self,
        map: &Map,
        body: usize,
        point: [f64; 2],
        depth: f64,
        swash: f64,
    ) -> Option<([f64; 2], f64)> {
        if swash <= 0.0 || depth >= 4.0 * map.profile.margin_height {
            return None;
        }
        if let Some(transform) = self.transforms.get(body)?.as_ref() {
            return transform.contour(map.bodies[body].stage.value, point);
        }
        let [dx, dz, coverage] = self.contour_offset(map, body, point);
        (coverage > 0.0).then(|| {
            (
                [point[0] + dx / coverage, point[1] + dz / coverage],
                coverage,
            )
        })
    }

    fn contour_offset(&self, map: &Map, body: usize, point: [f64; 2]) -> [f64; 3] {
        if let Some(transform) = &self.transforms[body] {
            return transform
                .contour(map.bodies[body].stage.value, point)
                .map_or([0.0; 3], |(reference, coverage)| {
                    [
                        (reference[0] - point[0]) * coverage,
                        (reference[1] - point[1]) * coverage,
                        coverage,
                    ]
                });
        }
        let mut contour = [0.0; 3];
        if let BodyKind::Chart(chart) = &map.bodies[body].kind {
            let mut total = 1.0;
            let own = map.own_level(body, point);
            for end in chart.ends.iter().filter(|end| !end.is_brink()) {
                let other = map.row(end.body, point);
                let weight = map.join_weight(end, point, own, other.level);
                if weight <= 0.0 {
                    continue;
                }
                let source = self.contour_offset(map, end.body, point);
                if weight >= 1.0 {
                    return source;
                }
                let relative = weight / (1.0 - weight);
                total += relative;
                for (offset, source) in contour.iter_mut().zip(source) {
                    *offset += relative * source;
                }
            }
            for offset in &mut contour {
                *offset /= total;
            }
        }
        contour
    }

    fn transform(
        &self,
        map: &Map,
        body: usize,
        point: [f64; 2],
        direction: usize,
        wavelength: f64,
    ) -> (f64, [f64; 2], f64) {
        if let Some(transform) = &self.transforms[body] {
            let stage = map.bodies[body].stage.value;
            let (lag, gradient) = transform.sample(direction, wavelength, stage, point);
            return (lag, gradient, transform.exposure(direction, stage, point));
        }
        let mut answer = (0.0, [0.0; 2], 1.0);
        if let BodyKind::Chart(chart) = &map.bodies[body].kind {
            let mut total = 1.0;
            let own_level = map.own_level(body, point);
            for end in chart.ends.iter().filter(|e| !e.is_brink()) {
                let other_row = map.row(end.body, point);
                let w = map.join_weight(end, point, own_level, other_row.level);
                if w <= 0.0 {
                    continue;
                }
                let other = self.transform(map, end.body, point, direction, wavelength);
                if w >= 1.0 {
                    return other;
                }
                let relative = w / (1.0 - w);
                total += relative;
                let f = relative / total;
                answer = (
                    answer.0 * (1.0 - f) + other.0 * f,
                    [0.0; 2],
                    answer.2 * (1.0 - f) + other.2 * f,
                );
            }
        }
        answer
    }
}

/// Borrowed assembled long-wave sheet, including transformation and shaping.
pub struct SurfSheet<'a> {
    incident: Option<Incident<'a>>,
    surf: &'a Surf,
    map: &'a Map,
    field: &'a Field,
    variances: [f64; 4],
    time: f64,
    body: usize,
}

impl<'a> SurfSheet<'a> {
    pub(crate) fn from_map(map: &'a Map, field: &'a Field, body: usize, time: f64) -> Option<Self> {
        let surf = map.surf.as_deref()?;
        let incident = surf
            .profile
            .section
            .breaker()
            .and_then(|run| Incident::new(run, field.layers[0].components(), time));
        Some(Self {
            incident,
            surf,
            map,
            field,
            variances: field.variances(),
            time,
            body,
        })
    }
}

impl SurfSheet<'_> {
    /// Supply the variance of short bands evaluated separately from this sheet.
    /// Their power still contributes to the depth limits of the long waves.
    #[must_use]
    pub fn with_short_wave_variances(mut self, variances: [f64; 3]) -> Self {
        self.variances[1..].copy_from_slice(&variances);
        self
    }

    fn evaluate(&self, rest: [f64; 2], time: f64) -> SheetPoint {
        self.kinematics(rest, time).0
    }

    // A pressure solution describes a measured transect. Across the
    // open sea use the shore transform's relaxation band, including
    // outside the chart, where the ambient waves alone remain.
    fn survey(&self, body: usize, rest: [f64; 2]) -> f64 {
        if matches!(self.map.bodies[body].kind, BodyKind::Sea)
            && self.surf.profile.section.breaker().is_some()
        {
            crate::shore::survey_weight(&self.map.bed, rest)
        } else {
            1.0
        }
    }

    fn kinematics(&self, rest: [f64; 2], time: f64) -> (SheetPoint, [f64; 4]) {
        let mut transport = [0.0; 4];
        // Horizontal displacement may carry a rest place across a chart seam.
        // Both sides must evaluate that place from the map's one owning row,
        // rather than continuing two different bodies through the same column.
        let owner = if self.map.bodies.len() > 1 {
            self.map.sample(rest)
        } else {
            None
        };
        let body = owner.map_or(self.body, |s| s.body);
        let row = owner.map_or_else(|| self.map.row(body, rest), |s| s.row);
        let depth = self
            .map
            .bed
            .height(rest)
            .map_or(f64::INFINITY, |h| row.level - h);
        let limited = limit(row, depth, self.variances, self.map.profile);
        let swash = limited.swash_depth;
        let cap = 0.6 * (depth + swash).max(0.0);
        if cap == 0.0 || row.gains[0] == 0.0 {
            return (
                SheetPoint {
                    world: rest,
                    height: 0.0,
                },
                transport,
            );
        }
        let contour = self.surf.contour(self.map, body, rest, depth, swash);
        if self.surf.profile.section.breaker().is_none()
            && swash > 0.0
            && depth <= INNER * swash
            && let Some((reference, coverage)) = contour
            && coverage >= 1.0
        {
            // The inner swash has zero horizontal travel, and its
            // entire vertical signal comes from the transported contour.
            let q = self.contour_phase(body, reference, row.gains[0], time, swash);
            return (
                SheetPoint {
                    world: rest,
                    height: SWASH_C * (depth + swash) * q,
                },
                transport,
            );
        }
        let survey = self.survey(body, rest);
        let fade = swash_fade(depth, swash) * survey;
        let mut re = 0.0;
        let mut im = 0.0;
        let mut gx = [0.0; 2];
        let mut gy = [0.0; 2];
        let mut displacement = [0.0; 2];
        let mut variance = 0.0;
        let spacing = self.map.bed.spacing;
        let step = spacing * 0.01;
        // Inside one bilinear cell the central difference is its exact
        // derivative. Keep the probes at cell edges and at body joins.
        let probes: [[([f64; 2], usize); 2]; 2] = std::array::from_fn(|axis| {
            [-step, step].map(|offset| {
                let mut p = rest;
                p[axis] += offset;
                let owner = if self.map.bodies.len() > 1 {
                    self.map.sample(p).map_or(body, |s| s.body)
                } else {
                    body
                };
                (p, owner)
            })
        });
        let use_gradient: [bool; 2] = std::array::from_fn(|axis| {
            depth.is_finite()
                && self.surf.transforms[body].is_some()
                && probes[axis].iter().all(|&(_, id)| id == body)
                && (0.01..=0.99)
                    .contains(&((rest[axis] - self.map.bed.origin[axis]) / spacing).fract())
        });
        let chop = self.field.layers[0].choppiness();
        for component in self.field.layers[0].components() {
            if component.amplitude == 0.0 {
                continue;
            }
            let k0 = component.wave_vector[0].hypot(component.wave_vector[1]);
            let wavelength = TAU / k0;
            let direction = shore_sector(component.wave_vector) as usize;
            let transform = (20.0..=640.0).contains(&wavelength) && depth.is_finite();
            let (lag, gradient, exposure) = if transform {
                self.surf
                    .transform(self.map, body, rest, direction, wavelength)
            } else {
                (0.0, [0.0; 2], 1.0)
            };
            // The section and shoaling fade in the swash. Keep the accumulated
            // travel time so the uprush stays on the incoming crest.
            let eligible = transform && lag.is_finite();
            let lag = if eligible { lag } else { 0.0 };
            let gain = if eligible {
                1.0 + (shoaling(k0, depth.max(self.surf.profile.lag_floor)) - 1.0) * fade
            } else {
                1.0
            };
            let amplitude = component.amplitude * row.gains[0] * exposure.sqrt() * gain;
            let phase = component.anchored_phase(rest, time) + k0 * lag;
            let (sin, cos) = phase.sin_cos();
            re += amplitude * cos;
            im += amplitude * sin;
            variance += 0.5 * amplitude.powi(2);
            let vector: [f64; 2] = std::array::from_fn(|axis| {
                if !eligible {
                    return component.wave_vector[axis];
                }
                if use_gradient[axis] {
                    return component.wave_vector[axis] + k0 * gradient[axis] * survey;
                }
                let [lo, hi] = probes[axis].map(|(p, owner)| {
                    self.surf
                        .transform(self.map, owner, p, direction, wavelength)
                        .0
                });
                let delta = if lo.is_finite() && hi.is_finite() {
                    (hi - lo) / (2.0 * step)
                } else {
                    0.0
                };
                component.wave_vector[axis] + k0 * delta * survey
            });
            let norm = vector[0].hypot(vector[1]);
            for axis in 0..2 {
                gx[axis] += amplitude * cos * vector[axis];
                gy[axis] += amplitude * sin * vector[axis];
                if norm > 0.0 {
                    displacement[axis] -= chop * amplitude * sin * vector[axis] / norm;
                }
            }
        }
        let envelope = re.hypot(im);
        let index = 2.0 * envelope
            / (self.surf.profile.breaker_ratio * depth.max(self.surf.profile.lag_floor));
        let scale = if variance > 0.0 {
            (cap / (4.0 * variance.sqrt())).min(1.0)
        } else {
            1.0
        };
        let mut displacement = displacement.map(|value| value * scale);
        let phase = im.atan2(re);
        let section = self.surf.profile.section.sample(phase, index);
        let mut height = re * scale + (section.height * envelope - re) * scale * fade;
        let vector = std::array::from_fn::<_, 2, _>(|axis| gx[axis] * re + gy[axis] * im);
        let norm = vector[0].hypot(vector[1]);
        if norm > 1e-20 {
            for axis in 0..2 {
                displacement[axis] += section.throw * envelope * scale * fade * vector[axis] / norm;
            }
        }
        if let Some(incident) = &self.incident {
            let (q, weight, across) = incident.sample::<true>(rest, time, row, depth, survey);
            height += (q[1] - height) * weight;
            let axis = incident.axis();
            transport = [q[2], q[3], weight, across];
            for k in 0..2 {
                displacement[k] += (axis[k] * q[0] - displacement[k]) * weight;
            }
        }
        if let Some((reference, coverage)) = contour {
            let support = smooth(coverage);
            let inner = contour_share(support, depth, swash, transport[2]);
            transport[2] *= 1.0 - inner;
            for distance in &mut displacement {
                *distance *= 1.0 - inner;
            }
            if inner > 0.0 {
                let q = self.contour_phase(body, reference, row.gains[0], time, swash);
                height = height * (1.0 - inner) + inner * SWASH_C * (depth + swash) * q;
            }
            if depth > INNER * swash
                && let Some(bed) = self
                    .map
                    .bed
                    .height(std::array::from_fn(|axis| rest[axis] + displacement[axis]))
            {
                let thickness = row.level - bed + height;
                let merge = support * smooth((depth / swash - INNER) / 0.1) * (1.0 - transport[2]);
                height += merge * (wet_floor(thickness, swash) - thickness);
            }
        }
        (
            SheetPoint {
                world: std::array::from_fn(|a| rest[a] + displacement[a]),
                height,
            },
            transport,
        )
    }

    fn contour_phase(&self, body: usize, point: [f64; 2], gain: f64, time: f64, swash: f64) -> f64 {
        let mut re = 0.0;
        let mut im = 0.0;
        let mut variance = 0.0;
        for component in self.field.layers[0].components() {
            if component.amplitude == 0.0 {
                continue;
            }
            let k = component.wave_vector[0].hypot(component.wave_vector[1]);
            let wavelength = TAU / k;
            let (lag, _, exposure) = if (20.0..=640.0).contains(&wavelength) {
                self.surf.transform(
                    self.map,
                    body,
                    point,
                    shore_sector(component.wave_vector) as usize,
                    wavelength,
                )
            } else {
                (0.0, [0.0; 2], 1.0)
            };
            let amplitude = component.amplitude * gain * exposure.sqrt();
            let phase =
                component.anchored_phase(point, time) + k * if lag.is_finite() { lag } else { 0.0 };
            let (sin, cos) = phase.sin_cos();
            re += amplitude * cos;
            im += amplitude * sin;
            variance += 0.5 * amplitude * amplitude;
        }
        let envelope = re.hypot(im);
        if envelope == 0.0 {
            return 0.0;
        }
        let scale = (0.6 * swash / (4.0 * variance.sqrt())).min(1.0);
        re / envelope * smooth(scale * envelope / (SWASH_C * swash))
    }

    fn derivatives(&self, rest: [f64; 2]) -> Sample {
        let h = 1e-4;
        let jac: [[f64; 3]; 2] = std::array::from_fn(|axis| {
            let mut a = rest;
            a[axis] -= h;
            let mut b = rest;
            b[axis] += h;
            let a = self.evaluate(a, self.time);
            let b = self.evaluate(b, self.time);
            [
                (b.world[0] - a.world[0]) / (2.0 * h),
                (b.world[1] - a.world[1]) / (2.0 * h),
                (b.height - a.height) / (2.0 * h),
            ]
        });
        let a = self.evaluate(rest, self.time - h);
        let b = self.evaluate(rest, self.time + h);
        let mut velocity = [
            (b.world[0] - a.world[0]) / (2.0 * h),
            (b.height - a.height) / (2.0 * h),
            (b.world[1] - a.world[1]) / (2.0 * h),
        ];
        let det = jac[0][0] * jac[1][1] - jac[0][1] * jac[1][0];
        let slope = [
            (jac[0][2] * jac[1][1] - jac[1][2] * jac[0][1]) / det,
            (jac[1][2] * jac[0][0] - jac[0][2] * jac[1][0]) / det,
        ];
        let (position, [along, up, weight, across]) = self.kinematics(rest, self.time);
        if weight > 0.0
            && let Some(incident) = &self.incident
        {
            // The panel labels redistribute by arclength. Their tangential
            // motion is not a current. Keep the kinematic normal speed of
            // the interpolated interface and take its tangential speed
            // from the pressure solution (or the bore flux after contact).
            let [x, z] = incident.axis();
            let flow = [along * x - across * z, up, along * z + across * x];
            let normal = [-slope[0], 1.0, -slope[1]];
            let slip = std::array::from_fn::<_, 3, _>(|i| flow[i] - velocity[i]);
            let vn = (normal[0] * slip[0] + slip[1] + normal[2] * slip[2])
                / (1.0 + slope[0] * slope[0] + slope[1] * slope[1]);
            for i in 0..3 {
                velocity[i] += weight * (slip[i] - vn * normal[i]);
            }
        }
        Sample {
            height: position.height,
            slope,
            velocity,
            height_dt: velocity[1] - slope[0] * velocity[0] - slope[1] * velocity[2],
        }
    }
}

impl Sheet for SurfSheet<'_> {
    fn forward(&self, rest: [f64; 2]) -> SheetPoint {
        self.evaluate(rest, self.time)
    }

    fn reach(&self, point: [f64; 2]) -> f64 {
        self.throw_reach().at(point).0
    }
}

impl SurfSheet<'_> {
    fn throw_reach(&self) -> ThrowReach<'_> {
        let waves = &self.field.layers[0];
        self.map
            .surf_throw_reach(waves.components(), waves.choppiness())
            .expect("prepared surf sheet")
    }
}

/// Bounds the horizontal displacement of a surf sheet for the current wave field.
pub struct ThrowReach<'a> {
    surf: &'a Surf,
    chop: f64,
    minimum_level: f64,
    first: f64,
    depth_bands: [(f64, f64, f64); 12],
    depth_scale: f64,
    swash: f64,
    ceilings: HashMap<u64, (f64, bool)>,
}

impl Map {
    /// Prepare the reach calculation shared by the model and body-query dispatch.
    pub fn surf_throw_reach<'a>(
        &'a self,
        components: &[thrum_sea_model::Component],
        chop: f64,
    ) -> Option<ThrowReach<'a>> {
        let surf = self.surf.as_deref()?;
        let mut bottom = surf.profile.lag_floor;
        let mut reach = ThrowReach {
            surf,
            chop,
            minimum_level: self.minimum_level(),
            first: 0.0,
            depth_bands: std::array::from_fn(|i| {
                let lower = bottom;
                bottom = if i == 11 { f64::INFINITY } else { lower * 2.0 };
                (lower, bottom, 0.0)
            }),
            depth_scale: 0.15 * (2.0 * components.len() as f64).sqrt(),
            swash: self.profile().margin_height,
            ceilings: HashMap::new(),
        };
        // A component has one wavenumber across all depth bands.
        // Keep the summation order within each band. Empty wind slots
        // need neither dispersion nor a group-speed calculation.
        for c in components.iter().filter(|c| c.amplitude != 0.0) {
            let k = c.wave_vector[0].hypot(c.wave_vector[1]);
            for (lower, _, sum) in &mut reach.depth_bands {
                *sum += c.amplitude * shoaling(k, *lower).max(1.0);
            }
        }
        reach.first = reach.ceiling(surf.profile.lag_floor).0;
        Some(reach)
    }

    fn minimum_level(&self) -> f64 {
        self.bodies
            .iter()
            .map(|b| {
                let base = if let BodyKind::Chart(c) = &b.kind {
                    c.levels.iter().copied().fold(b.level, f64::min)
                } else {
                    b.level
                };
                base + b.stage.min
            })
            .fold(f64::INFINITY, f64::min)
    }
}

impl ThrowReach<'_> {
    fn ceiling(&mut self, depth: f64) -> (f64, bool) {
        let key = depth.to_bits();
        if let Some(&bound) = self.ceilings.get(&key) {
            return bound;
        }
        let bound = self.depth_ceiling(depth, f64::INFINITY);
        self.ceilings.insert(key, bound);
        bound
    }

    /// Bound displacement over a cell with a known interval of still depths.
    /// Use an infinite upper depth for a cell that reaches beyond the bed.
    pub fn cell_bound(&self, depths: [f64; 2]) -> f64 {
        if depths[1] + self.swash <= 0.0 {
            return 0.0;
        }
        let floor = self.surf.profile.lag_floor;
        self.depth_ceiling(depths[0].max(floor), depths[1].max(floor))
            .0
    }

    fn depth_ceiling(&self, depth: f64, deepest: f64) -> (f64, bool) {
        // Within each depth band, shoaling is bounded by its shallow edge
        // and the limiter and section's amplitude cap by its deep edge.
        // The limiter's 4σ uses the same amplitudes as the horizontal sum,
        // so by Cauchy–Schwarz the sum divided by σ is at most sqrt(2N).
        let ratio = self.surf.profile.breaker_ratio * 0.5;
        let mut reach: f64 = 0.0;
        let mut throws = false;
        for &(lower, upper, amplitude) in &self.depth_bands {
            if upper < depth || lower > deepest {
                continue;
            }
            let lower = lower.max(depth);
            let upper = upper.min(deepest);
            let limited = if upper.is_infinite() {
                amplitude
            } else {
                amplitude.min(self.depth_scale * (upper + self.swash))
            };
            let mut departure: f64 = 0.0;
            for &(lo, hi, relative) in &self.surf.section_bands {
                if amplitude > lo * ratio * lower {
                    throws = true;
                    departure = departure.max(limited.min(hi * ratio * upper) * relative);
                }
            }
            reach = reach.max(self.chop.mul_add(limited, departure));
        }
        if let Some(run) = self.surf.profile.section.breaker() {
            reach = reach.max(run.reach());
            throws = true;
        }
        (reach, throws)
    }

    /// Return the reach in metres and whether any crest can be thrown into the column.
    pub fn at(&mut self, point: [f64; 2]) -> (f64, bool) {
        let floor = self.surf.profile.lag_floor;
        let minimum_level = self.minimum_level;
        let pyramid = &self.surf.pyramid;
        let depth = |reach| {
            pyramid
                .range(point, reach)
                .map_or(floor, |range| (minimum_level - range[1]).max(floor))
        };
        let mut reach = self.first;
        for _ in 0..2 {
            reach = self.ceiling(depth(reach)).0.min(reach);
        }
        (reach, self.ceiling(depth(reach)).1)
    }
}
