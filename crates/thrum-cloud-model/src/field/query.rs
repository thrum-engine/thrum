//! Combine procedural and placed sources at a world point or along a path.
use super::{Column, Density, Field, HeapedForm, puff::column::ProceduralColumn};
use crate::library::{HASHED_SCALE_MIN, HASHED_SCALE_SPAN};
use crate::{Directed, Error, Parameters, Shape, ShapeSource, State, smooth};
use std::f64::consts::PI;
use std::sync::Arc;

impl Field {
    /// Query world X/Y/Z at a committed state. Height does not alter a column.
    pub fn query(&self, point: [f64; 3], state: &State) -> Column {
        let air = state.to_air([point[0], point[2]]);
        let mut column = self.procedural_column(
            air,
            state.time(),
            state.parameters(),
            state.procedural_share(),
        );
        let hashed = self.hashed_at(air, state);
        for (shape, selection) in state
            .shapes()
            .iter()
            .map(|shape| (shape, state.shape_source(shape.id)))
            .chain(hashed.iter().map(|(shape, source)| (shape, Some(*source))))
        {
            let c = self.placed_column(air, shape, selection, state);
            if c.optical_depth > 0.0 {
                if column.optical_depth == 0.0 {
                    column = c;
                } else {
                    column.optical_depth += c.optical_depth;
                    column.base = column.base.min(c.base);
                    column.top = column.top.max(c.top);
                    column.coverage = column.coverage.max(c.coverage);
                }
            }
        }
        column
    }

    /// Evaluate procedural columns at an air-frame point and weather time.
    pub fn column(&self, air: [f64; 2], time: f64, parameters: Parameters) -> Column {
        self.procedural_column(air, time, parameters, 1.0)
    }

    /// Evaluate the procedural column for a weather-map row with its committed heaped-cloud share.
    pub fn procedural_column(
        &self,
        air: [f64; 2],
        time: f64,
        parameters: Parameters,
        share: f64,
    ) -> Column {
        self.procedural_parts(air, time, parameters, share).column
    }

    /// Evaluate the combined procedural column and its separate contributions.
    pub fn procedural_parts(
        &self,
        air: [f64; 2],
        time: f64,
        parameters: Parameters,
        share: f64,
    ) -> ProceduralColumn {
        let kind = self.kind(parameters.kind);
        let clear = Column {
            kind: parameters.kind,
            base: kind.base,
            top: kind.base,
            profile: kind.profile,
            ..Column::default()
        };
        if parameters.coverage == 0.0 && parameters.tower.is_none() {
            return ProceduralColumn {
                column: clear,
                heaped_top: kind.base,
                ..ProceduralColumn::default()
            };
        }
        match self.heaped_form {
            HeapedForm::Puffs => {
                self.puff_column(air, time, parameters, share, clear, self.profile.puff_fade)
            }
            HeapedForm::Plumes => self.plume_column(air, time, parameters, share, clear),
        }
    }

    /// Width of one placement block in the air frame, where the hash places the library.
    pub fn placed_block_width(&self, state: &State) -> Option<f64> {
        Some(state.hashed_shapes()?.block_width(self.profile.pitch))
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "shape blocks use integer floor coordinates"
    )]
    fn hashed_at(&self, air: [f64; 2], state: &State) -> Option<(Directed, ShapeSource)> {
        let width = self.placed_block_width(state)?;
        self.hashed_shape(air.map(|axis| (axis / width).floor() as i64), state)
    }

    /// Resolve a hash-selected placed cell by its air-frame block, independent of presentation.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "bounded hash choices and floor coordinates"
    )]
    pub fn hashed_shape(&self, block: [i64; 2], state: &State) -> Option<(Directed, ShapeSource)> {
        let placement = state.hashed_shapes()?;
        let library = state.library()?;
        let p = state.parameters();
        let period = self.profile.period;
        let [i, j] = block;
        // Stagger the lives of neighbouring blocks. A newly opened sky already
        // has mature cells, and a generation boundary cannot clear the horizon.
        let phase_offset = self.random(i, j, 0, 88);
        let cycle = state.time() / period - phase_offset;
        let generation = cycle.floor() as i64;
        let random = |stream| self.random(i, j, generation, stream);
        let share = placement.share(p.kind);
        let selected = smooth((share - random(80)) / 0.1);
        let covered = smooth((0.95 * smooth(p.coverage / 0.6) - random(81)) / 0.15);
        let birth = 0.12 * random(82) * period;
        let life = (0.55 + 0.25 * random(83)) * period;
        let age = ((cycle - generation as f64) * period - birth) / life;
        if selected == 0.0 || covered == 0.0 || !(0.0..1.0).contains(&age) {
            return None;
        }
        let envelope = (PI * age).sin().powi(2) * selected * covered;
        let count = library.shapes().len();
        let shape_count =
            count + usize::from(placement.includes_growth() && !library.growth().is_empty());
        let index = (random(84) * shape_count as f64) as usize;
        let source = if index == count {
            ShapeSource::Growth
        } else {
            ShapeSource::Library(u32::try_from(index).ok()?)
        };
        let slab = library.geometry(source)?;
        let width = placement.block_width(self.profile.pitch);
        let centre = [
            (i as f64 + 0.3 + 0.4 * random(85)) * width,
            (j as f64 + 0.3 + 0.4 * random(86)) * width,
        ];
        let scale = placement
            .scale_limit(self.profile.pitch, slab)
            .min(HASHED_SCALE_MIN + HASHED_SCALE_SPAN * random(89));
        let wind_heading = p.wind[1].atan2(p.wind[0]);
        let shape = Directed {
            id: random(87).to_bits(),
            centre,
            yaw: wind_heading - slab.heading,
            scale,
            footprint: Arc::clone(&slab.footprint),
            envelope,
            target: envelope,
            growth: age,
            growth_target: age,
        };
        Some((shape, source))
    }

    /// One density function shared by all consumers. `volume` resolves the voxel
    /// slab for a directed shape; absent slabs use the bounded column form.
    /// `weight` blends volume and column forms of the same condensate once.
    pub fn density<'a>(
        &self,
        point: [f64; 3],
        state: &State,
        fidelity: Density,
        volume: impl Fn(u64) -> Option<&'a Shape>,
        weight: f64,
    ) -> f64 {
        self.density_with_footprint(point, state, fidelity, volume, weight, false)
            .0
    }

    // Visibility knows a missing volume only by its integral and outline.
    // Preserve that column sum without changing the older Field density API.
    pub(crate) fn density_with_footprint<'a>(
        &self,
        point: [f64; 3],
        state: &State,
        fidelity: Density,
        volume: impl Fn(u64) -> Option<&'a Shape>,
        weight: f64,
        preserve_footprint: bool,
    ) -> (f64, bool) {
        let air = state.to_air([point[0], point[2]]);
        let p = state.parameters();
        let kind = self.kind(p.kind);
        let extinction = kind.extinction();
        let point_air = [air[0], point[1], air[1]];
        let noise = std::cell::LazyCell::new(|| {
            let shape = self.shape_noise(point_air);
            let detail = match fidelity {
                Density::Full => self.detail_noise(point_air),
                _ => self.profile.detail_mean,
            };
            (shape, detail)
        });
        let erode = |sigma, extinction, placed| {
            if sigma <= 0.0
                || extinction <= 0.0
                || self.profile.erosion == 0.0
                || matches!(fidelity, Density::Uneroded)
            {
                sigma
            } else {
                self.erode(sigma, extinction, noise.0, noise.1, placed)
            }
        };
        let mut sigma = self.puff_density(point_air, state, kind, fidelity);
        let mut used_footprint = false;
        let hashed = self.hashed_at(air, state);
        for (shape, selection) in state
            .shapes()
            .iter()
            .map(|shape| (shape, state.shape_source(shape.id)))
            .chain(hashed.iter().map(|(shape, source)| (shape, Some(*source))))
        {
            let column = self.placed_column(air, shape, selection, state);
            let column_sigma = column_density(column, point[1]);
            let voxels = volume(shape.id);
            used_footprint |= voxels.is_none()
                && column.optical_depth > 0.0
                && point[1] >= column.base
                && point[1] <= column.top;
            if preserve_footprint && voxels.is_none() {
                sigma += column_sigma;
                continue;
            }
            let volume_sigma = voxels.map_or(column_sigma, |v| {
                let local = local(air, shape);
                let floor = selection
                    .and_then(|source| state.library()?.geometry(source))
                    .map_or(0.0, |slab| slab.floor);
                v.density([
                    local[0],
                    (point[1] - kind.base) / shape.scale - floor,
                    local[1],
                ]) * shape.envelope
                    * extinction
            });
            let reference_extinction = extinction * selection.map_or(1.0, |_| shape.envelope);
            if selection.is_some() {
                let sigma_blended = volume_sigma * weight.clamp(0.0, 1.0)
                    + column_sigma * (1.0 - weight.clamp(0.0, 1.0));
                sigma += erode(sigma_blended, reference_extinction, true);
            } else {
                sigma += erode(volume_sigma, reference_extinction, false) * weight.clamp(0.0, 1.0)
                    + erode(column_sigma, reference_extinction, false)
                        * (1.0 - weight.clamp(0.0, 1.0));
            }
        }
        (sigma, used_footprint)
    }

    /// Midpoint f64 path reference, for any direction. The caller states a finite
    /// segment and sample count; direction must be a unit vector.
    pub fn optical_depth<'a>(
        &self,
        sample: &Sample,
        state: &State,
        fidelity: Density,
        volume: impl Fn(u64) -> Option<&'a Shape>,
        weight: f64,
    ) -> f64 {
        let step = sample.length / f64::from(sample.steps);
        (0..sample.steps)
            .map(|i| {
                let distance = (f64::from(i) + 0.5) * step;
                self.density(
                    std::array::from_fn(|j| sample.origin[j] + sample.direction[j] * distance),
                    state,
                    fidelity,
                    &volume,
                    weight,
                ) * step
            })
            .sum()
    }

    fn placed_column(
        &self,
        air: [f64; 2],
        shape: &Directed,
        source: Option<ShapeSource>,
        state: &State,
    ) -> Column {
        let p = state.parameters();
        let point = local(air, shape);
        let c = match (state.library(), source) {
            (Some(library), Some(source)) => library.column(source, shape.growth, point),
            _ => shape.footprint.column(point),
        };
        if c[0] == 0.0 || shape.envelope == 0.0 {
            return Column::default();
        }
        let t = self.kind(p.kind);
        Column {
            coverage: shape.envelope,
            kind: p.kind,
            base: t.base + c[1] * shape.scale,
            top: t.base + c[2] * shape.scale,
            age: shape.growth,
            optical_depth: c[0] * shape.scale * shape.envelope * t.extinction(),
            profile: t.profile,
        }
    }
}

fn local(air: [f64; 2], shape: &Directed) -> [f64; 2] {
    let x = (air[0] - shape.centre[0]) / shape.scale;
    let z = (air[1] - shape.centre[1]) / shape.scale;
    let (s, c) = shape.yaw.sin_cos();
    [c * x + s * z, -s * x + c * z]
}

fn column_density(column: Column, y: f64) -> f64 {
    if column.optical_depth == 0.0 || y <= column.base || y >= column.top {
        return 0.0;
    }
    let h = (y - column.base) / (column.top - column.base);
    let [rise, fall] = column.profile;
    let profile = smooth(h / rise) * (1.0 - smooth((h - (1.0 - fall)) / fall));
    column.optical_depth / (column.top - column.base) * profile / (1.0 - rise.midpoint(fall))
}

/// A stated path and tick for conformance comparison.
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    /// Committed tick identity supplied to the provider.
    pub tick: u64,
    /// World origin, metres.
    pub origin: [f64; 3],
    /// Unit direction.
    pub direction: [f64; 3],
    /// Path extent, metres.
    pub length: f64,
    /// Midpoint samples.
    pub steps: u32,
}

/// Maximum absolute provider error, with the sample index that exhibits it.
#[derive(Clone, Copy, Debug, Default)]
pub struct Conformance {
    /// Largest absolute difference.
    pub maximum: f64,
    /// Index of its witness.
    pub index: usize,
}

impl Conformance {
    /// Compare any column or Sun-depth provider with stated reference samples.
    /// # Errors
    /// Rejects nonfinite reference/provider results rather than hiding them.
    pub fn compare(
        samples: &[Sample],
        reference: impl Fn(&Sample) -> f64,
        provider: impl Fn(&Sample) -> f64,
    ) -> Result<Self, Error> {
        let mut result = Self::default();
        for (index, sample) in samples.iter().enumerate() {
            let a = reference(sample);
            let b = provider(sample);
            if !a.is_finite() || !b.is_finite() {
                return Err(Error::Invalid);
            }
            let difference = (a - b).abs();
            if difference > result.maximum {
                result = Self {
                    maximum: difference,
                    index,
                };
            }
        }
        Ok(result)
    }
}
