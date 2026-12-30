//! Responses shared by point samples and disc-filtered rain queries.
use crate::WaterError;
use thrum_sea_model::Sample;

/// One scheduled drop.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Drop {
    /// Its band.
    pub band: usize,
    /// Where it lands in its patch, metres from the patch's corner.
    pub place: [f64; 2],
    /// When it lands, seconds.
    pub time: f64,
    /// The tick it lands in, whose rate decides its birth.
    pub tick: i64,
    /// Its size class.
    pub class: usize,
    /// Its weight: 1 for a drop that falls, 0 for one that does not, between on the
    /// soft threshold.
    pub weight: f64,
}

/// One size class of scheduled drop: its share of the schedule and its ring on deep
/// water, row-major by age then radius.
#[derive(Clone, Debug, PartialEq)]
pub struct RingClass {
    /// Arrival-weighted mean diameter in metres of the drops generating
    /// this ring. Its streak and splash use the same physical size.
    pub diameter: f64,
    /// Share of scheduled drops of this class; the classes' shares sum to 1.
    pub share: f64,
    /// Height, metres.
    pub height: Vec<f64>,
    /// Radial slope, dh/dr.
    pub slope: Vec<f64>,
    /// Height's rate, dh/dt, metres a second.
    pub rate: Vec<f64>,
    /// The ring's squared height over the whole water at each age, m⁴.
    pub variance: Vec<f64>,
}

/// The prepared tables the rain bands read.
#[derive(Clone, Debug, PartialEq)]
pub struct RingTable {
    /// Spacing of the radii, metres; the first radius is 0.
    pub radius_step: f64,
    /// Radii in each row.
    pub radii: usize,
    /// Spacing of the ages, seconds; the first age is 0 and the last a ring's life.
    pub age_step: f64,
    /// Ages: rows.
    pub ages: usize,
    /// The scheduled drops' classes.
    pub classes: Vec<RingClass>,
    /// A ring's height on a depth over its height on deep water: (depth, ratio),
    /// ascending by depth, read linearly and held past the last.
    pub depth_response: Vec<[f64; 2]>,
    /// Share of the profile's count of scheduled drops that falls at a rain flux:
    /// (flux, share), ascending by flux, read linearly and held past the last.
    pub scheduled: Vec<[f64; 2]>,
    /// Steady squared slope of the drops below the cut at a rain flux: (flux, variance).
    pub moments: Vec<[f64; 2]>,
    /// How a drop's squared slope spreads over its age, at each age of the table; its
    /// sum times the age step is 1.
    pub moment_age: Vec<f64>,
}

impl RingTable {
    /// A ring's life, seconds.
    pub fn life(&self) -> f64 {
        self.age_step * (self.ages - 1) as f64
    }

    /// The furthest a ring reaches, metres.
    pub fn reach(&self) -> f64 {
        self.radius_step * (self.radii - 1) as f64
    }

    /// The depth response at a still depth: none on dry ground.
    pub fn response(&self, depth: f64) -> f64 {
        if depth.is_nan() || depth <= 0.0 {
            return 0.0;
        }
        curve(&self.depth_response, depth)
    }

    /// The share of the schedule that falls at a flux.
    pub fn scheduled_share(&self, flux: f64) -> f64 {
        if flux <= 0.0 {
            0.0
        } else {
            curve(&self.scheduled, flux).clamp(0.0, 1.0)
        }
    }

    /// One class's ring at a radius and age: height, radial slope and rate.
    pub fn ring(&self, class: usize, radius: f64, age: f64) -> [f64; 3] {
        if !(0.0..self.life()).contains(&age) || radius >= self.reach() || radius < 0.0 {
            return [0.0; 3];
        }
        let c = &self.classes[class];
        let (fa, fr) = (age / self.age_step, radius / self.radius_step);
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "indices of a nonnegative age and radius inside the table"
        )]
        let (ia, ir) = (
            (fa.floor() as usize).min(self.ages - 2),
            (fr.floor() as usize).min(self.radii - 2),
        );
        let (wa, wr) = (fa - ia as f64, fr - ir as f64);
        let at = |v: &[f64]| {
            let row = |a: usize| {
                let k = a * self.radii + ir;
                v[k] + (v[k + 1] - v[k]) * wr
            };
            row(ia) + (row(ia + 1) - row(ia)) * wa
        };
        [at(&c.height), at(&c.slope), at(&c.rate)]
    }

    pub(super) fn validate(&self) -> Result<(), WaterError> {
        let bad = |r| Err(WaterError::new("rain bands", r));
        let n = self.ages * self.radii;
        if self.ages < 2
            || self.radii < 2
            || !(self.age_step > 0.0 && self.radius_step > 0.0)
            || self.classes.is_empty()
            || self.moment_age.len() != self.ages
        {
            return bad("malformed ring table");
        }
        for c in &self.classes {
            if [&c.height, &c.slope, &c.rate].iter().any(|v| v.len() != n)
                || c.variance.len() != self.ages
                || !c.diameter.is_finite()
                || c.diameter <= 0.0
                || c.share.is_nan()
                || c.share < 0.0
            {
                return bad("malformed ring class");
            }
        }
        let share: f64 = self.classes.iter().map(|c| c.share).sum();
        if (share - 1.0).abs() > 1e-9 {
            return bad("ring classes' shares do not sum to one");
        }
        for t in [&self.depth_response, &self.scheduled, &self.moments] {
            if t.is_empty() || t.windows(2).any(|w| w[1][0] <= w[0][0]) {
                return bad("curve not ascending");
            }
        }
        Ok(())
    }
}

/// A curve read linearly between its points and held past either end.
pub(super) fn curve(points: &[[f64; 2]], x: f64) -> f64 {
    let k = points.partition_point(|p| p[0] <= x);
    if k == 0 {
        return points[0][1];
    }
    if k == points.len() {
        return points[k - 1][1];
    }
    let ([x0, y0], [x1, y1]) = (points[k - 1], points[k]);
    y0 + (y1 - y0) * (x - x0) / (x1 - x0)
}

pub(super) fn accumulate(out: &mut Sample, sample: Sample, weight: f64) {
    out.height += weight * sample.height;
    out.height_dt += weight * sample.height_dt;
    for (slope, delta) in out.slope.iter_mut().zip(sample.slope) {
        *slope += weight * delta;
    }
}
