//! Advected lift perturbations and the horizontal lattice shared by all deck types.
use crate::{lattice::lattice_random, smooth};
use std::sync::Arc;

pub(super) const SIDE: usize = 96;
const AREA: usize = SIDE * SIDE;
type Pair = [f32; 2];

/// Bounds and transport of a deck sampled at the current weather time.
/// The horizontal lattice is fixed to the site. Its material moves.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Deck {
    pub(super) axis: Axis,
    pub(super) travel: [f64; 2],
    pub(super) evaporation: f64,
    pub(super) scale: f64,
    pub(super) mixing: f64,
    columns: Vec<[f32; 4]>,
}

// Extensive fields cover a long slant path without reducing the
// density of the local grid. Use one monotone map on both axes.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Axis {
    pub(super) radius: f64,
    pub(super) local: f64,
}

impl Axis {
    pub(super) fn pitch(self) -> f64 {
        2. * self.local / SIDE as f64
    }

    // The penultimate column centre reaches the end of the longest
    // slant path. The last one is an empty interpolation apron.
    fn last(self) -> f64 {
        0.5 * self.local - 1.5 * self.pitch()
    }

    fn bend(self) -> f64 {
        if self.radius <= self.local {
            return 0.;
        }
        1. / self.last() - 1. / (Deck::PATH_LIMIT - 0.5 * self.local)
    }

    pub(super) fn distance(self, metre: f64) -> f64 {
        if self.radius <= self.local {
            return metre;
        }
        let d = (metre.abs() - 0.5 * self.local).max(0.);
        // At the join d/(1-k*d) has unit slope. Switch to a
        // linear segment beyond the farthest occupied column.
        let delta = if d > self.last() {
            Deck::PATH_LIMIT - 0.5 * self.local
                + (d - self.last()) / self.pitch() * (self.radius - Deck::PATH_LIMIT)
        } else {
            d / (1. - self.bend() * d)
        };
        metre + metre.signum() * (delta - d)
    }

    pub(super) fn unbend(self, x: f64) -> f64 {
        if self.radius <= self.local {
            return x;
        }
        let d = (x.abs() - 0.5 * self.local).max(0.);
        let edge = d.min(Deck::PATH_LIMIT - 0.5 * self.local);
        let u = edge / (1. + self.bend() * edge)
            + (d - edge) * self.pitch() / (self.radius - Deck::PATH_LIMIT);
        x - x.signum() * (d - u)
    }
}

impl Deck {
    pub(super) fn reset(&mut self) {
        self.columns.clear();
        self.evaporation = 0.;
        self.scale = 0.;
        self.mixing = 0.;
        self.axis = Axis::default();
        self.travel = [0.; 2];
    }

    /// Number of columns along each side, including a clear apron.
    pub const SIDE: usize = SIDE;
    /// Longest ray in an extensive deck, in metres. The final row
    /// and column on each side must lie beyond this distance.
    pub const PATH_LIMIT: f64 = 300_000.;

    /// Width of the site in metres, centred on the horizontal origin.
    pub fn width(&self) -> f64 {
        self.axis.radius * 2.
    }

    /// Half width before expansion, metres. Extensive decks keep
    /// the central half of the grid linear, then increase spacing
    /// out to [Self::PATH_LIMIT]. Local decks stay linear throughout.
    pub fn linear_radius(&self) -> f64 {
        self.axis.local
    }

    /// Displacement of the air through the site in metres.
    pub fn travel(&self) -> [f64; 2] {
        self.travel
    }

    /// Reciprocal distance to complete evaporation in the lower air, m⁻¹.
    pub fn evaporation(&self) -> f64 {
        self.evaporation
    }

    /// Vertical length of overturning eddies, metres.
    pub fn depth_scale(&self) -> f64 {
        self.scale
    }

    /// Unresolved mixing, from still to fully overturning air.
    pub fn mixing(&self) -> f64 {
        self.mixing
    }

    /// Cloud base, top (metres), peak liquid and rain at base (fractions).
    /// One horizontal grid per layer, lowest first. Row major in world X then Z.
    /// Samples lie at cell centres.
    pub fn columns(&self) -> &[[f32; 4]] {
        &self.columns
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the bounds check leaves room for both neighbouring columns"
    )]
    pub(in crate::front) fn concentrations(&self, [x, y, z]: [f64; 3]) -> [f64; 3] {
        if x.abs().max(z.abs()) >= self.axis.radius {
            return [0.; 3];
        }
        let scale = f64::from(SIDE as u32) / (2. * self.axis.local);
        let cell = |v: f64| self.axis.unbend(v) * scale + f64::from((SIDE - 1) as u32) * 0.5;
        let (u, v) = (cell(x), cell(z));
        let support = 0.0..f64::from((SIDE - 1) as u32);
        if !support.contains(&u) || !support.contains(&v) {
            return [0.; 3];
        }
        let at = v as usize * SIDE + u as usize;
        let sample = |i: usize| {
            let [base, top, peak, rain] = self.columns[i].map(f64::from);
            if top <= base || y >= top {
                return [0.; 2];
            }
            let t = (y - base) / (top - base);
            let liquid = peak * smooth(5.0 * t) * smooth(4.0 * (1.0 - t));
            let area = (1.0 - (base - y).max(0.0) * self.evaporation).max(0.);
            let falling = rain * area * area.sqrt() * smooth(1.0 - 6.0 * t);
            [liquid, falling]
        };
        let union = |i| {
            let mut water = sample(i);
            if self.columns.len() == AREA {
                return water;
            }
            for j in (i + AREA..self.columns.len()).step_by(AREA) {
                let other = sample(j);
                water = [water[0].max(other[0]), water[1].max(other[1])];
            }
            water
        };
        let [a, b, c, d] = [at, at + 1, at + SIDE, at + SIDE + 1].map(union);
        let mix = |i: usize| {
            let top = a[i] + (b[i] - a[i]) * u.fract();
            let bottom = c[i] + (d[i] - c[i]) * u.fract();
            top + (bottom - top) * v.fract()
        };
        [mix(0), 0., mix(1)]
    }
}

#[derive(Clone, Debug)]
pub(super) struct Patches(Arc<[Pair]>);

impl Patches {
    pub(super) fn new(seed: u32, wave_source: bool) -> Self {
        Self(patches(seed, wave_source))
    }

    pub(super) fn sample(
        &self,
        deck: &mut Deck,
        model: impl Fn(f64, f64, [f64; 2], f64) -> [f64; 4],
    ) {
        self.sample_with_lift(deck, |_, _| {}, |x, z, v, r, _| model(x, z, v, r));
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "the advected patch wraps into a fixed tile and finite profiles fit f32"
    )]
    pub(super) fn sample_with_lift(
        &self,
        deck: &mut Deck,
        lift: impl FnOnce(&[f64], &mut [[f32; 4]]),
        model: impl Fn(f64, f64, [f64; 2], f64, [f64; 2]) -> [f64; 4],
    ) {
        let side = f64::from(SIDE as u32);
        let step = deck.axis.pitch();
        let [u, v] = deck.travel.map(|a| (-a / step).rem_euclid(side));
        // Advect in metres. Advecting by indices accelerates distant
        // cloud through the stretched cells. Filter unresolved eddies.
        let axis: [_; SIDE] = std::array::from_fn(|i| {
            let at = (f64::from(i as u32) + 0.5 - side * 0.5) * step;
            let x = deck.axis.distance(at);
            let d = (at.abs() - deck.axis.local * 0.5).max(0.);
            // The derivative is 1/(1-k*d)². Beyond four local
            // pitches per column no resolved eddies remain.
            let scale = (1. - deck.axis.bend() * d).max(0.5);
            let stretch = 1. / (scale * scale);
            let resolve = 1.0 - smooth((stretch - 1.) / 3.);
            let phase = |shift: f64| {
                let offset = (shift + (x - at) / step).rem_euclid(side);
                ((i + offset as usize) % SIDE, offset.fract())
            };
            (x, phase(u), phase(v), resolve)
        });
        let field = &self.0;
        let base = deck.columns.len();
        deck.columns.resize(base + AREA, [0.; 4]);
        let skip = axis.partition_point(|a| a.0 < 0. && a.3 == 0.);
        let positions = axis.map(|a| a.0);
        lift(&positions[skip..SIDE - skip], &mut deck.columns[base..]);
        for (j, &(z, _, (iz, v), wz)) in axis.iter().enumerate() {
            let near = iz * SIDE;
            let far = (near + SIDE) % AREA;
            for (i, &(x, (a, u), _, wx)) in axis.iter().enumerate() {
                let resolution = wx.min(wz);
                // A zero outer ring lets clamped interpolation reach clear air.
                let border = i.min(j).min(SIDE - 1 - i.max(j));
                let b = (a + 1) % SIDE;
                let noise = std::array::from_fn(|k: usize| {
                    let row = |at: usize| {
                        f64::from(field[at + a][k]) * (1. - u) + f64::from(field[at + b][k]) * u
                    };
                    (row(near) * (1. - v) + row(far) * v) * resolution
                });
                let cell = &mut deck.columns[base + i + SIDE * j];
                let eddies = [f64::from(cell[0]), f64::from(cell[1])];
                let mut value = model(x, z, noise, resolution, eddies);
                let fade = if deck.axis.local < deck.axis.radius && border > 0 {
                    1.0
                } else {
                    smooth(f64::from(border as u32) / 5.)
                };
                value[2] *= fade;
                value[3] *= fade;
                *cell = value.map(|p| p as f32);
            }
        }
    }
}

// One shared tile. Difference in length scales separates a broad
// moist band from narrower variations in condensation height.
#[expect(
    clippy::cast_possible_truncation,
    reason = "bounded, seeded noise tile"
)]
fn patches(seed: u32, wave_source: bool) -> Arc<[Pair]> {
    let at = |x: usize, z: usize, period: usize, stream: u32| {
        let locate = |i: usize| {
            let span = SIDE / period;
            (
                i / span,
                smooth(f64::from((i % span) as u32) / f64::from(span as u32)),
            )
        };
        let (u, a) = locate(x);
        let (v, b) = locate(z);
        let node = |i, j| {
            lattice_random(
                seed,
                (i % period) as u32,
                (j % period) as u32,
                period as u32,
                stream,
            ) - 0.5
        };
        let row = |j| node(u, j) * (1.0 - a) + node(u + 1, j) * a;
        row(v) * (1.0 - b) + row(v + 1) * b
    };
    (0..AREA)
        .map(|i| {
            [182, 187].map(|stream| {
                let wave = |n| at(i % SIDE, i / SIDE, n, stream);
                if wave_source {
                    // Sample several moisture variations across a single lee wave.
                    (0.85 * wave(16) + 0.75 * wave(32) + 0.4 * wave(48)) as f32
                } else {
                    (wave(4) + 0.66 * wave(12) + 0.34 * wave(32)) as f32
                }
            })
        })
        .collect()
}
