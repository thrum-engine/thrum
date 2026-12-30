//! A feeder, its secondary updrafts, leading roll and released outflow.
use super::{ascent::Ascent, outflow, roll};

pub(super) const CELLS: usize = 11;

#[derive(Clone, Debug)]
pub(super) struct Cell {
    pub(super) along: f64,
    pub(super) offset: f64,
    pub(super) nose: f64,
    pub(super) start: f64,
    pub(super) trigger_delay: f64,
    pub(super) supply: f64,
    pub(super) radius: f64,
    pub(super) ascent: Ascent,
    pub(super) core: f64,
    pub(super) flanks: [Flank; 2],
    pub(super) phase: f64,
    // Source size and transit time through the head of the cold pool.
    pub(super) depth: f64,
    pub(super) roll: Option<roll::Roll>,
    pub(super) advance: f64,
    pub(super) turnover: f64,
    pub(super) organisation: f64,
    pub(super) descent: [f64; 3],
    pub(super) trail: Vec<outflow::Fragment>,
    pub(super) frozen_cap: f64,
}

/// A secondary updraft on the edge of the feeder. Its height, wind
/// integral and time to reach condensation come from its own path.
#[derive(Clone, Debug)]
pub(super) struct Flank {
    pub(super) ascent: Ascent,
    pub(super) core: f64,
    pub(super) side: f64,
    pub(super) delay: f64,
}

impl Cell {
    // Equal shares of the gust and incoming warm air, in the frame
    // of the boundary. Free air above it sees the full advance.
    pub(super) fn inflow(&self) -> f64 {
        0.5 * self.advance
    }

    /// A local pocket can only saturate as far as the inflow travels.
    /// The joined lanes of a line are already moist across their width.
    pub(super) fn moist_reach(&self, seconds: f64) -> f64 {
        if self.roll.is_some() {
            f64::INFINITY
        } else {
            self.inflow() * seconds.max(0.)
        }
    }

    pub(super) fn feeder_z(&self, phase: f64) -> f64 {
        self.offset - self.radius * (1.18 + 0.52 * phase.sin())
    }

    pub(super) fn gust(&self) -> roll::Gust {
        roll::Gust {
            along: self.along,
            radius: self.radius,
            nose: self.nose,
            phase: self.phase,
            turnover: self.turnover,
            base: self.ascent.base,
            inflow: self.inflow(),
        }
    }

    pub(super) fn release(&mut self, shear: [f64; 2], speed: f64) {
        self.trail = outflow::Fragment::from_shower(
            &outflow::Shower {
                ascent: &self.ascent,
                supply: self.supply,
                along: self.along,
                offset: self.offset,
                depth: self.depth,
                phase: self.phase,
                organisation: self.organisation,
                turnover: self.turnover,
                radius: self.radius,
            },
            shear,
            speed,
        );
    }
}

// Neighbouring lobes push on one current. Smooth the initial displacement
// over the lateral travel in a turnover, using the same reduced gravity as
// the advancing boundary. Keep the parent updrafts and rainfall in place.
pub(super) fn couple(cells: &mut [Cell; CELLS], speed: f64) {
    let sites = cells.each_ref().map(|c| (c.along, c.offset));
    for cell in cells {
        let length = speed * cell.turnover;
        if length > 0.0 {
            let mut weight = 0.0;
            let mut displacement = 0.0;
            for (x, z) in sites {
                let k = (-0.5 * ((x - cell.along) / length).powi(2)).exp();
                weight += k;
                displacement += k * z;
            }
            cell.nose = displacement / weight;
        }
    }
}

pub(super) fn random(seed: u32, index: usize, stream: u32) -> f64 {
    let site = u32::try_from(index).expect("fixed number of cells");
    crate::lattice::lattice_random(seed, site, 0, 0, stream)
}
