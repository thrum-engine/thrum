//! The water of a strip whose cycle has settled, to carry on from in place of a run from rest.
use super::super::{BreakerRun, mesh::STEPS};
use super::{
    flow::{Shore, Water},
    strip::{MAX_CELLS, Runup},
};
use crate::WaterError;

const MAGIC: [u8; 8] = *b"THRUMRU2";
/// A bed or a bore that differs by more is another one. Two programs that compute the same one agree far
/// closer than this.
const SAME: f32 = 1.0e-3;

/// What [`BreakerSection::settle_beach`](crate::BreakerSection::settle_beach) made: the water on every
/// cell of the strip at the start of a period, and the bed and the bore that it settled between.
#[derive(Clone, Debug, PartialEq)]
pub struct SettledBeach {
    // The row count also fixes the shape of the grid. The spacing, damping,
    // wave clock, transverse slope and delays determine every integration step.
    forcing: [f32; 5],
    delays: Vec<f32>,
    floor: Vec<f32>,
    inlet: Vec<[f32; 4]>,
    water: Vec<[f32; 4]>,
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "a thickness in metres and a flow, kept as the device keeps them"
)]
fn kept(water: &[Water]) -> Vec<[f32; 4]> {
    let cell = |w: &Water| [w.h, w.flux[0], w.flux[1], w.churn].map(|v| v as f32);
    water.iter().map(cell).collect()
}

fn poured(water: &[[f32; 4]]) -> Vec<Water> {
    let cell = |w: &[f32; 4]| {
        let [h, along, across, churn] = w.map(f64::from);
        Water {
            h,
            flux: [along, across],
            churn,
        }
    };
    water.iter().map(cell).collect()
}

fn same<'a>(a: impl Iterator<Item = &'a f32>, b: impl Iterator<Item = &'a f32>) -> bool {
    a.zip(b).all(|(a, b)| (a - b).abs() <= SAME)
}

impl SettledBeach {
    /// The strip before anything ran up it.
    #[expect(
        clippy::cast_possible_truncation,
        reason = "heights in metres, told apart to a millimetre"
    )]
    pub(super) fn still(shore: &Shore, strip: &Runup, run: &BreakerRun) -> Self {
        let [dx, dz] = strip.spacing;
        let [kx, kz] = run.wave.wave_vector;
        let kt = run.axis[0] * kz - run.axis[1] * kx;
        Self {
            forcing: [dx, dz, shore.flow.drag, run.wave.frequency(), kt].map(|v| v as f32),
            delays: strip.delays.iter().map(|&v| v as f32).collect(),
            floor: shore.flow.bed().iter().map(|&z| z as f32).collect(),
            inlet: kept(&shore.inlet),
            water: Vec::new(),
        }
    }

    pub(super) fn with(mut self, shore: &Shore) -> Self {
        self.water = kept(&shore.flow.water);
        self
    }

    /// Put the settled water on a strip that is at rest.
    pub(super) fn pour(
        &self,
        shore: &mut Shore,
        strip: &Runup,
        run: &BreakerRun,
    ) -> Result<(), WaterError> {
        let still = Self::still(shore, strip, run);
        let agrees = |a: &f32, b: &f32| (a - b).abs() <= 4.0 * f32::EPSILON * a.abs().max(b.abs());
        let here = self
            .forcing
            .iter()
            .zip(&still.forcing)
            .all(|(a, b)| agrees(a, b))
            && self.delays.len() == still.delays.len()
            && self
                .delays
                .iter()
                .zip(&still.delays)
                .all(|(a, b)| (a - b).abs() <= 4.0 * f32::EPSILON)
            && self.floor.len() == still.floor.len()
            && self.inlet.len() == still.inlet.len()
            && same(self.floor.iter(), still.floor.iter())
            && same(
                self.inlet.as_flattened().iter(),
                still.inlet.as_flattened().iter(),
            );
        if !here || self.water.len() != 2 * self.floor.len() - self.delays.len() {
            return Err(WaterError::new(
                "settled surf run-up",
                "the water settled on another beach or under another swell",
            ));
        }
        shore.flow.refine();
        shore.flow.water = poured(&self.water);
        Ok(())
    }

    /// The bytes to ship with a game.
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = MAGIC.to_vec();
        for count in [self.floor.len(), self.inlet.len(), self.water.len()] {
            bytes.extend(u32::try_from(count).unwrap_or(u32::MAX).to_le_bytes());
        }
        let values = [
            self.forcing.as_slice(),
            &self.delays,
            &self.floor,
            self.inlet.as_flattened(),
            self.water.as_flattened(),
        ];
        for value in values.into_iter().flatten() {
            bytes.extend(value.to_le_bytes());
        }
        bytes
    }

    /// Read what [`Self::to_bytes`] wrote.
    ///
    /// # Errors
    /// Rejects anything else.
    pub fn from_bytes(bytes: &[u8]) -> Result<Self, WaterError> {
        let error = || WaterError::new("settled surf run-up", "not the file of a settled beach");
        let words = bytes.strip_prefix(&MAGIC).ok_or_else(error)?;
        let (words, rest) = words.as_chunks::<4>();
        let (counts, values) = words.split_at_checked(3).ok_or_else(error)?;
        let counts = [counts[0], counts[1], counts[2]].map(|n| u32::from_le_bytes(n) as usize);
        let [cells, samples, refined] = counts;
        if cells > MAX_CELLS || samples != STEPS || !(cells..2 * cells).contains(&refined) {
            return Err(error());
        }
        let rows = cells * 2 - refined;
        if rows < 5
            || !cells.is_multiple_of(rows)
            || values.len() != 5 + rows + cells + 4 * (samples + refined)
            || !rest.is_empty()
            || !values
                .iter()
                .all(|&word| f32::from_le_bytes(word).is_finite())
        {
            return Err(error());
        }
        let values: Vec<f32> = values.iter().map(|&v| f32::from_le_bytes(v)).collect();
        let (forcing, values) = values.split_at(5);
        let (delays, values) = values.split_at(rows);
        let (floor, flows) = values.split_at_checked(counts[0]).ok_or_else(error)?;
        let (flows, odd) = flows.as_chunks::<4>();
        let (inlet, water) = flows.split_at_checked(counts[1]).ok_or_else(error)?;
        if !odd.is_empty() || water.len() != refined || water.iter().any(|w| w[0] < 0.) {
            return Err(error());
        }
        Ok(Self {
            forcing: forcing.try_into().map_err(|_| error())?,
            delays: delays.to_vec(),
            floor: floor.to_vec(),
            inlet: inlet.to_vec(),
            water: water.to_vec(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bed, BreakerSection, Component, G, Runup, RunupProfile, TAU};
    use super::SettledBeach;

    #[test]
    fn a_beach_goes_on_from_its_settled_water_as_from_rest() {
        let line = (-24..=96).map(|x| -f64::from(x) / 12.);
        let heights = line.collect::<Vec<_>>().repeat(5);
        let bed = Bed::new([-24., -2.], 1., [121, 5], heights).unwrap();
        let swell = Component {
            wave_vector: [-(TAU / 6.4).powi(2) / G, 0.],
            amplitude: 2.1 / 8.0_f64.sqrt(),
            phase: 0.,
        };
        let profile = RunupProfile {
            inland: 20.,
            half_width: 2.,
            drag: 0.005,
        };
        let section = BreakerSection::from_swell(&bed, 0., [80., 0.], [3., 0.], swell).unwrap();
        let run = section.breaker().unwrap();

        let (mut whole, mut shore) = Runup::shore(run, &bed, profile).unwrap();
        let still = SettledBeach::still(&shore, &whole, run);
        whole.settle(run, &mut shore).unwrap();
        let bytes = still.with(&shore).to_bytes();
        whole.keep(run, &mut shore).unwrap();

        let settled = SettledBeach::from_bytes(&bytes).unwrap();
        let (mut short, mut shore) = Runup::shore(run, &bed, profile).unwrap();
        settled.pour(&mut shore, &short, run).unwrap();
        short.keep(run, &mut shore).unwrap();
        assert_eq!(short.samples().len(), whole.samples().len());
        let pairs = short
            .samples()
            .as_flattened()
            .iter()
            .zip(whole.samples().as_flattened());
        assert!(pairs.map(|(a, b)| (a - b).abs()).fold(0., f32::max) < 1.0e-3);

        let (_, mut rougher) = Runup::shore(
            run,
            &bed,
            RunupProfile {
                drag: 0.5,
                ..profile
            },
        )
        .unwrap();
        let before = rougher.flow.water.len();
        assert!(settled.pour(&mut rougher, &short, run).is_err());
        assert_eq!(rougher.flow.water.len(), before);

        let (_, mut higher) = Runup::shore(run, &bed, profile).unwrap();
        higher.inlet[0].h += 0.01;
        assert!(settled.pour(&mut higher, &short, run).is_err());
        let mut oversized = bytes.clone();
        oversized[8..12].copy_from_slice(&u32::MAX.to_le_bytes());
        assert!(SettledBeach::from_bytes(&oversized).is_err());
        assert!(SettledBeach::from_bytes(&bytes[1..]).is_err());
        assert!(SettledBeach::from_bytes(&bytes[..bytes.len() - 4]).is_err());
    }
}
