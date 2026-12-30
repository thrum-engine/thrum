//! The validated field and the lattice shared by column and point samplers.
pub(super) mod billow;
pub(super) mod cell;
pub(super) mod plume;
pub(super) mod puff;
pub(super) mod query;
mod tower;

use crate::{Error, Parameters, lattice::lattice_random, smooth, unit};
use cell::Cell;
use puff::clusters::Neighbourhoods;

/// How many times finer than the noise volume heaps read it first, shared by puffs and plumes.
pub const HEAPED_COARSE_SCALE: f64 = 1.45;
/// Air-frame offset of the fine erosion octave before wrapping, in metres.
pub const HEAPED_FINE_OFFSET: [f64; 3] = [811.0, 243.0, 1601.0];

/// Game-supplied row of the type axis. No engine presets exist.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Type {
    /// Shared condensation height, metres.
    pub base: f64,
    /// Minimum and maximum cell depth, metres.
    pub depth: [f64; 2],
    /// Liquid water kg/m³.
    pub liquid_water: f64,
    /// Droplet radius, metres.
    pub droplet_radius: f64,
    /// Share of the evolving deck, 0..=1.
    pub deck: f64,
    /// Bottom and top smooth-fade fractions of cloud depth; positive, sum ≤ 1.
    pub profile: [f64; 2],
}

impl Type {
    /// Extinction from liquid water and droplet radius, m⁻¹.
    pub fn extinction(self) -> f64 {
        3.0 * self.liquid_water / (2.0 * 1000.0 * self.droplet_radius)
    }
}

/// Structural constants; a control change never moves the lattice.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Horizontal lattice pitch, metres.
    pub pitch: f64,
    /// Generation period, weather seconds.
    pub period: f64,
    /// Detail erosion at its mean, 0..=1.
    pub detail_mean: f64,
    /// Shape threshold and edge-detail strength, 0..=1; zero disables erosion.
    pub erosion: f64,
    /// Depth along a puff surface normal needed to reach its core, metres.
    pub puff_fade: f64,
    /// Maximum heaped-cloud erosion threshold, in 0..1. Zero disables erosion.
    pub puff_erosion: f64,
}

/// Source density used by the heaped portion of a weather field.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum HeapedForm {
    /// Analytic spheres used by the original heaped field.
    #[default]
    Puffs,
    /// Baked, connected volumetric updrafts.
    Plumes,
}

/// Pointwise uneroded column. Clear air retains the weather's type and base,
/// with top equal to base and zero coverage, age and optical depth.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Column {
    /// Dimensional coverage/profile.
    pub coverage: f64,
    /// Interpolated type axis.
    pub kind: f64,
    /// Bottom height, metres.
    pub base: f64,
    /// Top height, metres.
    pub top: f64,
    /// Dominant cell's fractional life.
    pub age: f64,
    /// Bound on vertical optical depth, dimensionless.
    pub optical_depth: f64,
    /// Game's bottom/top vertical fade fractions.
    pub profile: [f64; 2],
}

/// Evaluation fidelity; all variants use the same uneroded column.
#[derive(Clone, Copy, Debug)]
pub enum Density {
    /// No shape or detail erosion, for the query's exact bound.
    Uneroded,
    /// Shape erosion and detail at its mean.
    Coarse,
    /// Shape erosion and spatial detail.
    Full,
}

/// CPU field authority; construction validates all profile/type data once.
pub struct Field {
    heaped_form: HeapedForm,
    seed: u32,
    profile: Profile,
    types: Vec<Type>,
    // Derived only on the first CPU query. A renderer checking its configuration
    // needs neither cache. Neither one participates in weather identity.
    pub(super) texels: crate::noise::ShapeTexels,
    neighbourhoods: Neighbourhoods,
}

impl Field {
    /// The first thing in which `other` holds different clouds, or none.
    #[must_use]
    pub fn difference(&self, other: &Self) -> Option<&'static str> {
        [
            (self.seed == other.seed, "seed"),
            (self.profile == other.profile, "model"),
            (self.types == other.types, "list of cloud types"),
            (self.heaped_form == other.heaped_form, "heaped form"),
        ]
        .into_iter()
        .find_map(|(same, what)| (!same).then_some(what))
    }

    /// Create a stateless field with at least two type rows.
    /// # Errors
    /// Rejects invalid dimensions, water content, radii or shares.
    pub fn new(seed: u32, profile: Profile, types: Vec<Type>) -> Result<Self, Error> {
        if !profile.pitch.is_finite()
            || profile.pitch <= 0.0
            || !profile.puff_fade.is_finite()
            || profile.puff_fade <= 0.0
            || !(0.0..1.0).contains(&profile.puff_erosion)
            || !profile.period.is_finite()
            || profile.period <= 0.0
            || !unit(profile.detail_mean)
            || !unit(profile.erosion)
            || types.len() < 2
            || types.iter().any(|t| {
                !t.base.is_finite()
                    || !t.depth.iter().all(|v| v.is_finite() && *v > 0.0)
                    || t.depth[0] > t.depth[1]
                    || !t.liquid_water.is_finite()
                    || t.liquid_water < 0.0
                    || !t.droplet_radius.is_finite()
                    || t.droplet_radius <= 0.0
                    || !unit(t.deck)
                    || !t.profile.iter().all(|&v| v.is_finite() && v > 0.0)
                    || t.profile.iter().sum::<f64>() > 1.0
            })
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            heaped_form: HeapedForm::default(),
            seed,
            profile,
            types,
            texels: crate::noise::ShapeTexels::default(),
            neighbourhoods: Neighbourhoods::default(),
        })
    }

    /// Derive one site's generation independently of query order.
    pub fn cell(&self, i: i64, j: i64, g: i64) -> Cell {
        let h = |stream| self.random(i, j, g, stream);
        Cell {
            identity: [i, j, g],
            birth: (g as f64 + self.random(i, j, 0, 1) + h(2)) * self.profile.period,
            life: self.profile.period * (0.4 + 0.6 * h(3)),
            centre: [
                (i as f64 + h(5)) * self.profile.pitch,
                (j as f64 + h(6)) * self.profile.pitch,
            ],
            threshold: h(4),
            radius: self.profile.pitch * (0.3 + 0.5 * h(7).powi(2)),
            // The life envelope already biases young and old cells toward
            // shallow profiles. Sample the authored mature depth range evenly.
            depth: h(8),
        }
    }

    /// Select the heaped source for this field.
    #[must_use]
    pub fn with_heaped_form(mut self, form: HeapedForm) -> Self {
        self.heaped_form = form;
        self
    }

    /// Heaped source shared by point density and the weather products.
    pub fn heaped_form(&self) -> HeapedForm {
        self.heaped_form
    }

    fn deck(&self, air: [f64; 2], time: f64, parameters: Parameters, t: Type) -> (f64, f64) {
        let n = self.noise(
            [
                air[0] / (4.0 * self.profile.pitch),
                air[1] / (4.0 * self.profile.pitch),
                time / (2.0 * self.profile.period),
            ],
            20,
        );
        let filling = smooth((parameters.coverage - 0.45) / 0.55);
        let gaps = 6.2 * t.deck.powi(3) * filling * (1.0 - filling);
        let opening = if gaps > 0.0 {
            // Separate neighbourhoods within a broken deck open and close as
            // their own part of the field evolves. The closed sheet keeps the
            // broad thickness gradient and its full optical depth.
            n + gaps
                * (self.noise(
                    [
                        air[0] / self.profile.pitch,
                        air[1] / self.profile.pitch,
                        time / self.profile.period,
                    ],
                    21,
                ) - 0.5)
        } else {
            n
        };
        let threshold = 1.0 - 1.3 * filling;
        let deck = t.deck * smooth((opening - threshold) / 0.2);
        (deck, t.depth[0] * deck.powf(0.7) * (0.6 + 0.4 * n))
    }

    fn erode(&self, sigma: f64, extinction: f64, shape: f64, detail: f64, placed: bool) -> f64 {
        let signal = (sigma / extinction).min(1.0);
        let threshold = self.profile.erosion * (1.0 - shape);
        if placed {
            let edge = smooth((signal - 0.45 * threshold) / 0.28);
            return sigma * edge * (1.0 - 0.20 * self.profile.erosion * detail * (1.0 - edge));
        }
        let edge = (1.0 - threshold).clamp(0.0001, 0.12);
        let shaped = ((signal - threshold) / edge).clamp(0.0, 1.0);
        let eroded = (shaped - self.profile.erosion * detail * (1.0 - shaped)).max(0.0);
        sigma * eroded
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped type table coordinate"
    )]
    pub(crate) fn kind(&self, kind: f64) -> Type {
        let position = kind.clamp(0.0, 1.0) * (self.types.len() - 1) as f64;
        let i = (position.floor() as usize).min(self.types.len() - 2);
        let a = self.types[i];
        let b = self.types[i + 1];
        let f = position - i as f64;
        let mix = |a, b| a + (b - a) * f;
        Type {
            base: mix(a.base, b.base),
            depth: std::array::from_fn(|j| mix(a.depth[j], b.depth[j])),
            liquid_water: mix(a.liquid_water, b.liquid_water),
            droplet_radius: mix(a.droplet_radius, b.droplet_radius),
            deck: mix(a.deck, b.deck),
            profile: std::array::from_fn(|j| mix(a.profile[j], b.profile[j])),
        }
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "hash deliberately wraps integer coordinates to 32 bits"
    )]
    pub(crate) fn random(&self, i: i64, j: i64, g: i64, stream: u32) -> f64 {
        lattice_random(self.seed, i as u32, j as u32, g as u32, stream)
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "noise lattice uses integer floor coordinates"
    )]
    pub(crate) fn noise(&self, point: [f64; 3], stream: u32) -> f64 {
        let index = point.map(|p| p.floor() as i64);
        let f = point.map(|p| smooth(p - p.floor()));
        let mut sum = 0.0;
        for x in 0..=1 {
            for y in 0..=1 {
                for z in 0..=1 {
                    let w = |axis: usize, offset| if offset == 0 { 1.0 - f[axis] } else { f[axis] };
                    sum += w(0, x)
                        * w(1, y)
                        * w(2, z)
                        * self.random(
                            index[0].wrapping_add(x),
                            index[1].wrapping_add(y),
                            index[2].wrapping_add(z),
                            stream,
                        );
                }
            }
        }
        sum
    }
}
