//! Fixed terrain and the validated ground weather recipe.
use crate::{Density, Error, smooth, unit};

pub(super) mod exchange;
pub(super) mod radiation;
mod rolling;
mod sample;

/// One game-supplied surface node. Water below ground is dry land.
#[derive(Clone, Copy, Debug)]
pub struct SurfacePoint {
    /// Terrain height, metres.
    pub ground: f64,
    /// Optional water level, metres.
    pub water: Option<f64>,
}

/// Validated world-anchored surface grid, with a box-averaged datum.
/// Outside the grid the nearest boundary value is extended. Preparation uses
/// summed areas for the datum and a two-pass chamfer distance for the shore.
pub struct Surface {
    origin: [f64; 2],
    size: [usize; 2],
    spacing: f64,
    heights: Vec<f64>,
    datum: Vec<f64>,
    shore: Vec<f64>,
}

impl Surface {
    /// Prepare a surface; `window` is the full width of the datum box in metres.
    /// Nodes are X-major, then Z. Shore distances use the eight-neighbour metric.
    /// # Errors
    /// Rejects invalid dimensions, count, heights, spacing or window.
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "window bounded to grid dimensions before integer conversion"
    )]
    pub fn new(
        origin: [f64; 2],
        size: [usize; 2],
        spacing: f64,
        window: f64,
        nodes: &[SurfacePoint],
    ) -> Result<Self, Error> {
        if size.contains(&0)
            || size[0].checked_mul(size[1]) != Some(nodes.len())
            || !origin.iter().all(|x| x.is_finite())
            || !spacing.is_finite()
            || spacing <= 0.0
            || !(spacing * (size[0] as f64 + size[1] as f64)).is_finite()
            || !window.is_finite()
            || window < 0.0
            || nodes
                .iter()
                .any(|p| !p.ground.is_finite() || p.water.is_some_and(|w| !w.is_finite()))
        {
            return Err(Error::Invalid);
        }
        let heights: Vec<_> = nodes
            .iter()
            .map(|p| p.water.map_or(p.ground, |w| w.max(p.ground)))
            .collect();
        let wet: Vec<_> = nodes
            .iter()
            .map(|p| p.water.is_some_and(|w| w >= p.ground))
            .collect();
        let stride = size[0] + 1;
        let mut prefix = vec![0.0; stride * (size[1] + 1)];
        for z in 0..size[1] {
            let mut row = 0.0;
            for x in 0..size[0] {
                row += heights[z * size[0] + x];
                prefix[(z + 1) * stride + x + 1] = prefix[z * stride + x + 1] + row;
            }
        }
        let radius = (window / (2.0 * spacing))
            .floor()
            .min(size[0].max(size[1]) as f64) as usize;
        let mut datum = vec![0.0; nodes.len()];
        for z in 0..size[1] {
            for x in 0..size[0] {
                let (a, b) = (x.saturating_sub(radius), (x + radius + 1).min(size[0]));
                let (c, d) = (z.saturating_sub(radius), (z + radius + 1).min(size[1]));
                datum[z * size[0] + x] =
                    (prefix[d * stride + b] - prefix[d * stride + a] - prefix[c * stride + b]
                        + prefix[c * stride + a])
                        / ((b - a) * (d - c)) as f64;
            }
        }
        let to_water = distances(&wet, true, size, spacing);
        let to_land = distances(&wet, false, size, spacing);
        let shore = wet
            .iter()
            .enumerate()
            .map(|(i, &w)| if w { to_land[i] } else { -to_water[i] })
            .collect();
        Ok(Self {
            origin,
            size,
            spacing,
            heights,
            datum,
            shore,
        })
    }

    /// Origin, dimensions and node spacing of the world-anchored grid.
    pub fn grid(&self) -> ([f64; 2], [usize; 2], f64) {
        (self.origin, self.size, self.spacing)
    }

    /// Surface height, datum and shore distance at grid nodes, X fastest.
    pub fn nodes(&self) -> impl ExactSizeIterator<Item = [f64; 3]> + '_ {
        self.heights
            .iter()
            .zip(&self.datum)
            .zip(&self.shore)
            .map(|((&height, &datum), &shore)| [height, datum, shore])
    }

    /// Surface height, averaged datum and signed shore distance (positive on water).
    pub fn sample(&self, point: [f64; 2]) -> [f64; 3] {
        [
            self.read(&self.heights, point),
            self.read(&self.datum, point),
            self.read(&self.shore, point),
        ]
    }

    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "clamped surface coordinates"
    )]
    fn read(&self, values: &[f64], point: [f64; 2]) -> f64 {
        let p: [f64; 2] = std::array::from_fn(|i| {
            ((point[i] - self.origin[i]) / self.spacing).clamp(0.0, (self.size[i] - 1) as f64)
        });
        let i = p.map(|v| v.floor() as usize);
        let f = [p[0] - i[0] as f64, p[1] - i[1] as f64];
        let mut value = 0.0;
        for z in 0..2 {
            for x in 0..2 {
                let index = (i[1] + z).min(self.size[1] - 1) * self.size[0]
                    + (i[0] + x).min(self.size[0] - 1);
                value += values[index]
                    * if x == 0 { 1.0 - f[0] } else { f[0] }
                    * if z == 0 { 1.0 - f[1] } else { f[1] };
            }
        }
        value
    }
}

fn distances(wet: &[bool], target: bool, size: [usize; 2], spacing: f64) -> Vec<f64> {
    // No opposite surface means no shore, even for a grid smaller than the
    // requested margin. A finite sentinel keeps interpolation's zero weights safe.
    let cap = f64::MAX / 16.0;
    let mut d: Vec<_> = wet
        .iter()
        .map(|&w| if w == target { 0.0 } else { cap })
        .collect();
    for reverse in [false, true] {
        for n in 0..d.len() {
            let i = if reverse { d.len() - 1 - n } else { n };
            let x = i % size[0];
            let z = i / size[0];
            let mut take = |j: usize, cost: f64| {
                d[i] = d[i].min(d[j] + cost);
            };
            if reverse {
                if x + 1 < size[0] {
                    take(i + 1, spacing);
                }
                if z + 1 < size[1] {
                    take(i + size[0], spacing);
                    if x > 0 {
                        take(i + size[0] - 1, spacing * 2.0_f64.sqrt());
                    }
                    if x + 1 < size[0] {
                        take(i + size[0] + 1, spacing * 2.0_f64.sqrt());
                    }
                }
            } else {
                if x > 0 {
                    take(i - 1, spacing);
                }
                if z > 0 {
                    take(i - size[0], spacing);
                    if x > 0 {
                        take(i - size[0] - 1, spacing * 2.0_f64.sqrt());
                    }
                    if x + 1 < size[0] {
                        take(i - size[0] + 1, spacing * 2.0_f64.sqrt());
                    }
                }
            }
        }
    }
    d
}

/// Which surface supports a row.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Affinity {
    /// All surfaces.
    Any,
    /// Water, fading to zero within the shore margin on land.
    Water,
    /// Land only; fades toward the shore on land, zero on water.
    Land,
}

/// One game-authored ground-condensate row, with no engine presets.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Fog {
    /// Physical liquid water kg/m³.
    pub liquid_water: f64,
    /// Droplet radius, metres.
    pub droplet_radius: f64,
    /// Maximum rise of the top with amount, metres.
    pub depth: f64,
    /// Pooled top starts this far below the datum, metres.
    pub depression: f64,
    /// Soft top depth, metres.
    pub softness: f64,
    /// Blend of even depth and datum-level pooling.
    pub pooling: f64,
    /// Whether the bank extent travels in the air frame.
    pub drifting: bool,
    /// Surface affinity.
    pub affinity: Affinity,
    /// Air-frame bank centre X/Z, metres.
    pub centre: [f64; 2],
    /// Bank half extents, metres; outer half fades smoothly.
    pub radius: [f64; 2],
    /// Noise erosion share, 0..=1.
    pub noise: f64,
    /// Noise scale, metres.
    pub noise_scale: f64,
    /// Take amount from cooling and moisture instead of the game.
    pub radiative: bool,
}

impl Fog {
    /// Same physical extinction as a cloud type, m⁻¹.
    pub fn extinction(self) -> f64 {
        3.0 * self.liquid_water / (2.0 * 1000.0 * self.droplet_radius)
    }

    fn valid(self) -> bool {
        [self.liquid_water, self.depth, self.depression]
            .iter()
            .all(|v| v.is_finite() && *v >= 0.0)
            && [self.droplet_radius, self.softness, self.noise_scale]
                .iter()
                .chain(self.radius.iter())
                .all(|v| v.is_finite() && *v > 0.0)
            && self.centre.iter().all(|v| v.is_finite())
            && unit(self.pooling)
            && unit(self.noise)
    }
}

/// Numerical constants for ground rows and their radiative day. Angles in degrees.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundProfile {
    /// Shore fade distance on each side, metres.
    pub shore_margin: f64,
    /// Wind speeds at start/end of calm suppression, m/s.
    pub calm: [f64; 2],
    /// Night factor transitions across these Sun elevations.
    pub twilight: [f64; 2],
    /// Cooling response time, seconds.
    pub cooling_seconds: f64,
    /// Base warming response time, seconds.
    pub warming_seconds: f64,
}

/// Validated table and profile. Surface data and rows remain game supplied.
#[derive(PartialEq)]
pub struct Ground {
    pub(crate) rows: Vec<Fog>,
    profile: GroundProfile,
    noise_stretch: [f64; 2],
    noise_rate: f64,
    top_variation: f64,
    heat_flux: Option<f64>,
}

impl Ground {
    fn calm(&self, wind: [f64; 2]) -> f64 {
        let [start, end] = self.profile.calm;
        1. - smooth((wind[0].hypot(wind[1]) - start) / (end - start))
    }

    /// Validate a fog table and its profile.
    /// # Errors
    /// Rejects invalid coefficients, extents and response times.
    pub fn new(profile: GroundProfile, rows: Vec<Fog>) -> Result<Self, Error> {
        if rows.iter().any(|r| !r.valid())
            || [
                profile.shore_margin,
                profile.cooling_seconds,
                profile.warming_seconds,
            ]
            .iter()
            .any(|v| !v.is_finite() || *v <= 0.0)
            || [profile.calm, profile.twilight]
                .iter()
                .any(|a| !a.iter().all(|v| v.is_finite()) || a[0] >= a[1])
            || profile.calm[0] < 0.0
        {
            return Err(Error::Invalid);
        }
        Ok(Self {
            rows,
            profile,
            noise_stretch: [1.0; 2],
            noise_rate: 1.0,
            top_variation: 0.0,
            heat_flux: None,
        })
    }

    /// Stretch the fog noise along the horizontal world axes by these ratios.
    /// An anisotropic field keeps its resolved shape in the visible near medium.
    /// # Errors
    /// Refuses stretch ratios outside 0.125 to 8.
    pub fn with_noise_stretch(mut self, stretch: [f64; 2]) -> Result<Self, Error> {
        if !stretch
            .into_iter()
            .all(|value| (0.125..=8.0).contains(&value))
        {
            return Err(Error::Invalid);
        }
        self.noise_stretch = stretch;
        Ok(self)
    }

    /// Horizontal fog noise stretch, in X/Z order.
    #[must_use]
    pub fn noise_stretch(&self) -> [f64; 2] {
        self.noise_stretch
    }

    /// Scale the internal shape evolution, not the bank's world-space wind
    /// transport or the condensate's solar cooling.
    /// # Errors
    /// Refuses non-finite multipliers and values outside 0.125 to 64.
    pub fn with_noise_rate(mut self, multiplier: f64) -> Result<Self, Error> {
        if !(0.125..=64.0).contains(&multiplier) {
            return Err(Error::Invalid);
        }
        self.noise_rate = multiplier;
        Ok(self)
    }

    /// Time input to the fog noise, using the same clock on CPU and GPU.
    #[must_use]
    pub fn noise_time(&self, weather_seconds: f64) -> f64 {
        weather_seconds * self.noise_rate
    }

    /// Let the moving air field lower the mist top by up to this many metres.
    /// The unmodulated column remains a conservative bound.
    /// # Errors
    /// Refuses non-finite variation and values outside 0 to 32 metres.
    pub fn with_top_variation(mut self, meters: f64) -> Result<Self, Error> {
        if !(0.0..=32.0).contains(&meters) {
            return Err(Error::Invalid);
        }
        self.top_variation = meters;
        Ok(self)
    }

    /// Maximum reduction of each column top by the air field, in metres.
    #[must_use]
    pub fn top_variation(&self) -> f64 {
        self.top_variation
    }

    /// The authored rows in the same order as the state's amounts.
    pub fn rows(&self) -> &[Fog] {
        &self.rows
    }

    /// Distance over which affinity fades at the shore, in metres.
    pub fn shore_margin(&self) -> f64 {
        self.profile.shore_margin
    }

    /// Uneroded bottom and top of one row. Empty amount has zero depth.
    /// # Panics
    /// Panics if `row` is outside this table, as with indexing any authored row.
    pub fn column(&self, row: usize, surface: &Surface, point: [f64; 2], amount: f64) -> [f64; 2] {
        let [height, datum, _] = surface.sample(point);
        let r = self.rows[row];
        let top = height + amount * r.depth + r.pooling * (datum - height - r.depression);
        [
            height,
            if amount <= 0.0 {
                height
            } else {
                top.max(height)
            },
        ]
    }

    /// Resolve turbulent transport inside the ground rows. The game supplies
    /// upward sensible heat flux in W/m². Wind shear drives mixing even when
    /// the flux is zero. The row's noise share controls the fraction stirred.
    /// The ordinary moisture, cooling and shore controls still set its bounds.
    ///
    /// # Errors
    /// Rejects flux outside 0..=450 W/m² and zero-depth rows.
    pub fn with_rolling_mist(mut self, heat_flux: f64) -> Result<Self, Error> {
        if !(0.0..=450.).contains(&heat_flux) || self.rows.iter().any(|r| r.depth <= 0.) {
            return Err(Error::Invalid);
        }
        self.heat_flux = Some(heat_flux);
        Ok(self)
    }

    pub(crate) fn near_density(&self) -> Density {
        if self.heat_flux.is_some() {
            Density::Full
        } else {
            Density::Coarse
        }
    }
}
