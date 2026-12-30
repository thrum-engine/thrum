//! Rain in the one water: two rain bands, wave layers beside
//! the wind's that are a function of time and of the rain's committed rate over the last
//! second, and keep nothing of their own between evaluations. Drops fall on a schedule
//! drawn from a hash of place and time; a scheduled drop falls if the rate at the tick it
//! lands passes its threshold. A point's height and slopes are the sum of the rings of
//! the drops that landed within reach in the last second, each read from a prepared table
//! of a ring's height by radius and age. The drops below the schedule's cut are not drawn:
//! their squared slope goes into the bands' moments over the same history.
//!
//! The ring tables are data a rain model makes; this crate takes them as data. Every
//! body's row has a rain gain: the exposure at its surface times the depth response.
use crate::WaterError;
use std::sync::{Arc, OnceLock};
use thrum_sea_model::Sample;

mod footprint;
mod rings;
pub(crate) mod surface;
use footprint::{Band, Footprints};
pub use rings::{Drop, RingClass, RingTable};
use rings::{accumulate, curve};

/// The share of the rain that reaches a point (x, y, z), from none under a roof to all
/// under open sky. Shelter is content: it reads no camera and keeps no state.
pub trait Exposure: Send + Sync {
    /// Prepared canopy columns, when this exposure can also run on the GPU.
    fn canopy_grid(&self) -> Option<CanopyGrid> {
        None
    }

    /// Exposure at a world point.
    fn exposure(&self, point: [f64; 3]) -> f64;
}

/// Prepared canopy columns. Each column holds two (underside, transmission) pairs.
#[derive(Clone, Debug, Default)]
pub struct CanopyGrid {
    /// Corner of the first column, in world metres.
    pub origin: [f64; 2],
    /// Column width in metres.
    pub cell: f64,
    /// Columns in x and z.
    pub size: [usize; 2],
    /// Width of the square over which exposure is averaged, in metres.
    pub edge_width: f64,
    /// Vertical smoothing half-width in metres for sparse material wetness.
    /// Physical rain exposure uses the layer boundaries.
    pub material_half_width: f32,
    /// Cell coordinates of sparse columns, in the same order as their layers.
    /// Empty for a dense row-major lattice.
    pub sparse_cells: Vec<[u32; 2]>,
    /// Layers of each column, ordered x then z when dense.
    pub columns: Vec<[[f64; 2]; 2]>,
}

/// Open sky everywhere.
#[derive(Clone, Copy, Debug, Default)]
pub struct OpenSky;

impl Exposure for OpenSky {
    fn canopy_grid(&self) -> Option<CanopyGrid> {
        Some(CanopyGrid {
            cell: 1.0,
            ..CanopyGrid::default()
        })
    }

    fn exposure(&self, _: [f64; 3]) -> f64 {
        1.0
    }
}

/// The rain's committed rate over the last second: the flux of each tick, kilograms a
/// square metre a second, committed with the tick.
#[derive(Clone, Debug, PartialEq)]
pub struct RateHistory {
    /// A tick's length, seconds; tick `j` covers `[j, j + 1)` times it.
    pub tick: f64,
    /// The latest committed tick.
    pub last: i64,
    /// Fluxes of the ticks ending at `last`, oldest first.
    pub rates: Vec<f64>,
}

impl RateHistory {
    /// A history of no rain.
    pub fn dry(tick: f64, last: i64, len: usize) -> Self {
        Self {
            tick,
            last,
            rates: vec![0.0; len],
        }
    }

    /// Commit the next tick's flux, dropping the oldest.
    pub fn commit(&mut self, flux: f64) {
        if !self.rates.is_empty() {
            self.rates.remove(0);
            self.rates.push(flux);
        }
        self.last += 1;
    }

    /// The flux at a tick: none before the history, and the latest after it.
    pub fn rate(&self, tick: i64) -> f64 {
        let first = self.last - i64::try_from(self.rates.len()).unwrap_or(i64::MAX) + 1;
        if tick < first || self.rates.is_empty() {
            0.0
        } else if tick >= self.last {
            self.rates[self.rates.len() - 1]
        } else {
            #[expect(
                clippy::cast_sign_loss,
                clippy::cast_possible_truncation,
                reason = "an offset inside the history"
            )]
            let k = (tick - first) as usize;
            self.rates[k]
        }
    }

    /// Whether any tick of the history holds rain.
    pub fn raining(&self) -> bool {
        self.rates.iter().any(|&r| r > 0.0)
    }

    /// The tick a time falls in.
    pub fn tick_of(&self, time: f64) -> i64 {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "a tick index of a finite time"
        )]
        let j = (time / self.tick).floor() as i64;
        j
    }
}

/// The rain bands' physical profile. Never a quality setting.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RainBandsProfile {
    /// The two periodic patches' sides, metres.
    pub patches: [f64; 2],
    /// Scheduled drops a square metre a second at full share, over both bands.
    pub count: f64,
    /// Schedule cells along a patch's side.
    pub cells: usize,
    /// Length of a schedule bin, seconds.
    pub bin: f64,
    /// Width of the soft threshold on the scheduled share.
    pub soft: f64,
    /// Seed of the schedule's hash.
    pub seed: u64,
}

impl Default for RainBandsProfile {
    fn default() -> Self {
        Self {
            patches: [6.4, 6.4 * 1.25_f64.sqrt()],
            count: 128.0,
            cells: 8,
            bin: 0.125,
            soft: 0.02,
            seed: 0x7261_696e,
        }
    }
}

/// The two rain bands: a function of the display's time and the committed rate history.
#[derive(Clone)]
pub struct RainBands {
    profile: RainBandsProfile,
    table: Arc<RingTable>,
    footprints: Arc<OnceLock<Footprints>>,
    history: RateHistory,
    exposure: Arc<dyn Exposure>,
}

impl std::fmt::Debug for RainBands {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RainBands")
            .field("profile", &self.profile)
            .field("history", &self.history)
            .finish_non_exhaustive()
    }
}

const PHI: u64 = 0x9e37_79b9_7f4a_7c15;

fn mix(mut z: u64) -> u64 {
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn hash(parts: &[u64]) -> u64 {
    parts.iter().fold(PHI, |h, &p| mix(h ^ p.wrapping_add(PHI)))
}

#[expect(
    clippy::cast_precision_loss,
    reason = "53 random bits as a uniform value in [0, 1)"
)]
fn uniform(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

#[expect(clippy::cast_sign_loss, reason = "a signed index's bits for a hash")]
fn bits(v: i64) -> u64 {
    v as u64
}

impl RainBands {
    /// World width of the non-repeating impact patch, in metres. The
    /// centre snaps to this spacing divided by the cascade resolution.
    pub const NEAR_SIDE: f64 = 6.4;

    /// Rain bands over a history, sheltered by an exposure.
    /// # Errors
    /// Refuses a malformed table or profile, a ring that reaches past half a patch or a
    /// schedule cell that would count a drop twice, and a history shorter than a ring's
    /// life.
    pub fn new(
        profile: RainBandsProfile,
        table: Arc<RingTable>,
        history: RateHistory,
        exposure: Arc<dyn Exposure>,
    ) -> Result<Self, WaterError> {
        table.validate()?;
        let bad = |r| Err(WaterError::new("rain bands", r));
        if !profile.patches.iter().all(|p| p.is_finite() && *p > 0.0)
            || !profile.count.is_finite()
            || profile.count < 0.0
            || profile.cells == 0
            || i64::try_from(profile.cells).is_err()
            || !profile.bin.is_finite()
            || profile.bin <= 0.0
            || !profile.soft.is_finite()
            || profile.soft <= 0.0
        {
            return bad("invalid profile");
        }
        for &l in &profile.patches {
            let cell = l / profile.cells as f64;
            let span = (table.reach() / cell).ceil();
            if table.reach() >= 0.5 * l || 2.0 * span + 1.0 > profile.cells as f64 {
                return bad("a ring reaches past its patch's schedule");
            }
        }
        let out = Self {
            profile,
            footprints: Arc::default(),
            table,
            history: RateHistory::dry(1.0, 0, 0),
            exposure,
        };
        let mut out = out;
        out.set_history(history)?;
        Ok(out)
    }

    /// Commit a new history with the tick.
    /// # Errors
    /// Refuses a history shorter than a ring's life, or with a negative or nonfinite rate.
    pub fn set_history(&mut self, history: RateHistory) -> Result<(), WaterError> {
        if !(history.tick.is_finite() && history.tick > 0.0)
            || history.rates.iter().any(|r| !r.is_finite() || *r < 0.0)
            || (history.rates.len() as f64) * history.tick < self.table.life() + history.tick
        {
            return Err(WaterError::new(
                "rain bands",
                "invalid history or one shorter than a ring's life",
            ));
        }
        self.history = history;
        Ok(())
    }

    /// The committed history.
    pub fn history(&self) -> &RateHistory {
        &self.history
    }

    /// The prepared tables.
    pub fn table(&self) -> &RingTable {
        &self.table
    }

    /// Retain the immutable schedule while a projected field uses its rates.
    /// A replacement table must invalidate the field even at an unchanged stream cursor.
    pub fn table_lease(&self) -> Arc<RingTable> {
        Arc::clone(&self.table)
    }

    /// The profile.
    pub fn profile(&self) -> RainBandsProfile {
        self.profile
    }

    /// The prepared columns for evaluating exposure in a shader.
    pub fn canopy_grid(&self) -> Option<CanopyGrid> {
        self.exposure.canopy_grid()
    }

    /// Whether a tick within a ring's lifetime held rain at this display time.
    pub fn active(&self, time: f64) -> bool {
        let history = &self.history;
        (history.tick_of(time - self.table.life())..=history.tick_of(time))
            .any(|tick| history.rate(tick) > 0.0)
    }

    /// Exposure at a world point.
    pub fn exposure(&self, point: [f64; 3]) -> f64 {
        self.exposure.exposure(point)
    }

    /// Use the same shelter and weather authority for the prepared view
    /// and the map's physical queries. The rate history stays intact.
    #[must_use]
    pub fn with_exposure(mut self, exposure: Arc<dyn Exposure>) -> Self {
        self.exposure = exposure;
        self
    }

    /// Weight of a scheduled drop with threshold `u` at a flux: none at no rain, all at
    /// full share, soft between.
    fn weight(&self, flux: f64, u: f64) -> f64 {
        if flux <= 0.0 {
            return 0.0;
        }
        let f = self.table.scheduled_share(flux);
        let s = self.profile.soft;
        ((f * (1.0 + s) - u) / s).clamp(0.0, 1.0)
    }

    /// Drops scheduled in one cell and bin of a band, landed or not.
    fn cell_drops(&self, band: usize, cell: [i64; 2], bin: i64, out: &mut Vec<Drop>) {
        let p = &self.profile;
        let n = i64::try_from(p.cells).unwrap_or(i64::MAX);
        let side = p.patches[band] / p.cells as f64;
        let (ci, cj) = (cell[0].rem_euclid(n), cell[1].rem_euclid(n));
        let key = [p.seed, band as u64, bits(ci), bits(cj), bits(bin)];
        let lambda = 0.5 * p.count * side * side * p.bin;
        // A Poisson count by inversion of one uniform value.
        let u = uniform(hash(&key));
        let (mut k, mut term) = (0_u64, (-lambda).exp());
        let mut sum = term;
        while u > sum && k < 64 {
            k += 1;
            term *= lambda / k as f64;
            sum += term;
        }
        for m in 0..k {
            let h = |s: u64| uniform(hash(&[key[0], key[1], key[2], key[3], key[4], m, s]));
            let time = (bin as f64 + h(1)) * p.bin;
            let tick = self.history.tick_of(time);
            let mut pick = h(3);
            let mut class = self.table.classes.len() - 1;
            for (c, ring) in self.table.classes.iter().enumerate() {
                if pick < ring.share {
                    class = c;
                    break;
                }
                pick -= ring.share;
            }
            out.push(Drop {
                band,
                place: [
                    (cell[0] as f64 + h(4)) * side,
                    (cell[1] as f64 + h(5)) * side,
                ],
                time,
                tick,
                class,
                weight: self.weight(self.history.rate(tick), h(2)),
            });
        }
    }

    /// Every drop of a band whose ring is alive at a time, over its whole patch, with
    /// places inside the patch.
    pub fn drops(&self, band: usize, time: f64) -> Vec<Drop> {
        let mut out = Vec::new();
        self.drops_into(band, time, &mut out);
        out
    }

    /// Write the live schedule into caller-owned storage, reusing its capacity.
    pub fn drops_into(&self, band: usize, time: f64, out: &mut Vec<Drop>) {
        out.clear();
        let n = i64::try_from(self.profile.cells).unwrap_or(i64::MAX);
        let life = self.table.life();
        let (b0, b1) = self.bins(time - life, time);
        for bin in b0..=b1 {
            for cj in 0..n {
                for ci in 0..n {
                    self.cell_drops(band, [ci, cj], bin, out);
                }
            }
        }
        out.retain(|d| d.time <= time && d.time > time - life);
    }

    fn bins(&self, from: f64, to: f64) -> (i64, i64) {
        #[expect(
            clippy::cast_possible_truncation,
            reason = "bin indices of finite times"
        )]
        let b = |t: f64| (t / self.profile.bin).floor() as i64;
        (b(from), b(to))
    }

    /// The two bands at unit gain: height, slopes and height's rate at a world point and
    /// time.
    pub fn sample(&self, point: [f64; 2], time: f64) -> Sample {
        let mut out = Sample::default();
        if self.active(time) {
            let mut drops = Vec::new();
            for band in 0..2 {
                let sample = self.sample_band(band, point, time, &mut drops);
                accumulate(&mut out, sample, 1.0);
            }
        }
        out
    }

    /// Height, slope and height rate filtered over a disc in metres.
    /// Use [Self::query] to share the live drops across stations.
    pub fn sample_footprint(&self, point: [f64; 2], time: f64, radius: f64) -> Sample {
        self.query(time).sample(point, radius)
    }

    /// Prepare the live drop lists and patch mean for one tick's batch of stations.
    pub fn query(&self, time: f64) -> RainQuery<'_> {
        RainQuery::new(self, time)
    }

    fn footprints(&self) -> &Footprints {
        self.footprints.get_or_init(|| Footprints::new(&self.table))
    }

    fn sample_band(
        &self,
        band: usize,
        point: [f64; 2],
        time: f64,
        drops: &mut Vec<Drop>,
    ) -> Sample {
        let mut out = Sample::default();
        let life = self.table.life();
        let reach = self.table.reach();
        let (b0, b1) = self.bins(time - life, time);
        let l = self.profile.patches[band];
        let side = l / self.profile.cells as f64;
        let u = [point[0].rem_euclid(l), point[1].rem_euclid(l)];
        #[expect(clippy::cast_possible_truncation, reason = "cell indices in a patch")]
        let (ci, cj, span) = (
            (u[0] / side).floor() as i64,
            (u[1] / side).floor() as i64,
            (reach / side).ceil() as i64,
        );
        for dj in -span..=span {
            for di in -span..=span {
                for bin in b0..=b1 {
                    drops.clear();
                    self.cell_drops(band, [ci + di, cj + dj], bin, drops);
                    for d in &*drops {
                        let age = time - d.time;
                        if d.weight <= 0.0 || age < 0.0 || age >= life {
                            continue;
                        }
                        let v = [u[0] - d.place[0], u[1] - d.place[1]];
                        let r = v[0].hypot(v[1]);
                        if r >= reach {
                            continue;
                        }
                        let [h, dr, dt] = self.table.ring(d.class, r, age);
                        out.height += d.weight * h;
                        out.height_dt += d.weight * dt;
                        if r > 0.0 {
                            out.slope[0] += d.weight * dr * v[0] / r;
                            out.slope[1] += d.weight * dr * v[1] / r;
                        }
                    }
                }
            }
        }
        out
    }

    /// Sum over the ticks of the last second of a value of each tick's flux, weighted by
    /// a function of the tick's age.
    fn over_history(
        &self,
        time: f64,
        value: impl Fn(f64) -> f64,
        by_age: impl Fn(f64) -> f64,
    ) -> f64 {
        let h = &self.history;
        let life = self.table.life();
        let (from, to) = (h.tick_of(time - life), h.tick_of(time));
        let mut sum = 0.0;
        for j in from..=to {
            let rate = h.rate(j);
            if rate <= 0.0 {
                continue;
            }
            let age = time - (j as f64 + 0.5) * h.tick;
            if (0.0..life).contains(&age) {
                sum += value(rate) * by_age(age) * h.tick;
            }
        }
        sum
    }

    fn at_age(&self, v: &[f64], age: f64) -> f64 {
        let f = age / self.table.age_step;
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "an index of a nonnegative age inside the table"
        )]
        let i = (f.floor() as usize).min(self.table.ages - 2);
        let w = f - i as f64;
        v[i] + (v[i + 1] - v[i]) * w
    }

    /// The squared slope the drops below the cut add to the bands' moments at unit gain,
    /// summed over the history with a ring's decay. Exactly nothing a second after the
    /// last rain.
    pub fn moments(&self, time: f64) -> f64 {
        self.over_history(
            time,
            |rate| curve(&self.table.moments, rate),
            |age| self.at_age(&self.table.moment_age, age),
        )
    }

    /// The bands' height variance at unit gain: each tick's scheduled drops' rings,
    /// squared over the water, at their age.
    pub fn variance(&self, time: f64) -> f64 {
        let c = &self.table.classes;
        self.over_history(
            time,
            |rate| self.profile.count * self.table.scheduled_share(rate),
            |age| {
                c.iter()
                    .map(|k| k.share * self.at_age(&k.variance, age))
                    .sum()
            },
        )
    }
}

/// The rain bands at one tick, shared by every station of a query batch.
pub struct RainQuery<'a> {
    rain: &'a RainBands,
    fields: Option<(&'a Footprints, [Band; 2])>,
    height: f64,
}

impl<'a> RainQuery<'a> {
    fn new(rain: &'a RainBands, time: f64) -> Self {
        let fields = rain.active(time).then(|| {
            let footprints = rain.footprints();
            let bands = std::array::from_fn(|band| {
                Band::new(
                    &rain.table,
                    footprints,
                    rain.profile.patches[band],
                    time,
                    rain.drops(band, time),
                )
            });
            (footprints, bands)
        });
        let height = fields
            .as_ref()
            .map_or(0.0, |_| 4.0 * rain.variance(time).sqrt());
        Self {
            rain,
            fields,
            height,
        }
    }

    /// Height, world-axis slopes and height rate at unit gain, before current carriage.
    pub fn sample(&self, point: [f64; 2], radius: f64) -> Sample {
        let Some((footprints, bands)) = &self.fields else {
            return Sample::default();
        };
        footprints.sample(&self.rain.table, bands, point, radius)
    }
}
