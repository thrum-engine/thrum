//! Travel-time routing on the two surveyed faces of a sill.
//! A section holds at most one interval of water. Its ends are fractions
//! of the distance across the section. Coalescing intervals preserves
//! volume and mean launch head even when a faster front catches a tail.
use super::{
    Bed,
    channel::{Step, Strip},
};
use crate::GRAVITY;

#[derive(Clone, Copy, Default)]
struct Section {
    volume: f64,
    head: f64,
    start: f64,
    end: f64,
}

impl Section {
    fn receive(&mut self, volume: f64, head: f64, start: f64, end: f64) {
        if self.volume == 0. {
            *self = Self {
                volume,
                head,
                start,
                end,
            };
        } else {
            self.volume += volume;
            self.head += (head - self.head) * (volume / self.volume);
            self.start = self.start.min(start);
            self.end = self.end.max(end);
        }
    }
}

/// One downhill path with water still in flight, ordered by strip and side.
pub(super) struct Stream {
    pub strip: usize,
    pub side: usize,
    cells: Vec<Section>,
}

pub(super) struct Column {
    pub cell: usize,
    pub direction: [f64; 2],
    pub volume: f64,
    pub arrival: f64,
    pub speed: f64,
    pub upper: f64,
}

/// Integrate the head of the packets that actually crossed the toe.
/// A gate can close while they are travelling.
#[derive(Default)]
pub(super) struct Delivery {
    pub volume: f64,
    moment: f64,
}

impl Delivery {
    fn accept(&mut self, volume: f64, head: f64) {
        self.volume += volume;
        self.moment += volume * head;
    }

    pub(super) fn head(&self) -> f64 {
        self.moment / self.volume
    }
}

impl Stream {
    pub(super) fn new(strip: usize, side: usize) -> Self {
        Self {
            strip,
            side,
            cells: Vec::new(),
        }
    }

    pub(super) fn volume(&self) -> f64 {
        self.cells.iter().map(|cell| cell.volume).sum()
    }

    pub(super) fn columns<'a>(
        &'a self,
        strip: &'a Strip,
        bed: &'a Bed,
        level: f64,
    ) -> impl Iterator<Item = Column> + 'a {
        self.cells
            .iter()
            .zip(&strip.paths[self.side])
            .flat_map(move |(c, step)| {
                let level = level - critical_depth(c.head);
                // The pool owns the inundated end of a section. Keep the
                // travelling volume on its dry neighbour until it arrives.
                let fraction = if bed.heights[step.neighbour] < level {
                    0.
                } else if bed.heights[step.cell] < level {
                    1.
                } else {
                    step.share
                };
                let speed = step.speed(c.head);
                [(step.cell, 1. - fraction), (step.neighbour, fraction)]
                    .into_iter()
                    .filter_map(move |(cell, w)| {
                        let volume = c.volume * w;
                        (volume > 0.).then_some(Column {
                            cell,
                            direction: step.direction,
                            volume,
                            arrival: 0.,
                            speed,
                            upper: strip.crest + c.head,
                        })
                    })
            })
    }

    // Stop at the first pool cell. On a descending path the wet cells
    // are a suffix. A rising pool can swallow a front between two ticks.
    pub(super) fn drain(&mut self, strip: &Strip, level: f64) -> Delivery {
        let path = &strip.paths[self.side];
        let mut delivered = Delivery::default();
        for (c, step) in self.cells.iter_mut().zip(path) {
            if c.volume > 0. && level >= step.bed + critical_depth(c.head) {
                delivered.accept(c.volume, c.head);
                *c = Section::default();
            }
        }
        delivered
    }

    pub(super) fn route(
        &mut self,
        previous: Option<&Self>,
        strip: &Strip,
        level: f64,
        dt: f64,
        pulse: Pulse,
    ) -> Delivery {
        let path = &strip.paths[self.side];
        let mut delivered = Delivery::default();
        if pulse.volume > 0. {
            let volume = self.send(
                &path[..exposed(path, level, pulse.head)],
                0,
                (dt - pulse.seconds).max(0.),
                pulse,
            );
            delivered.accept(volume, pulse.head);
        }
        if let Some(old) = previous {
            for (i, (c, step)) in old.cells.iter().zip(path).enumerate() {
                if c.volume == 0. {
                    continue;
                }
                let span = step.length / step.speed(c.head);
                let pulse = Pulse {
                    volume: c.volume,
                    seconds: (c.end - c.start) * span,
                    head: c.head,
                };
                let volume = self.send(
                    &path[..exposed(path, level, pulse.head)],
                    i,
                    dt + c.start * span,
                    pulse,
                );
                delivered.accept(volume, pulse.head);
            }
        }
        delivered
    }

    // Intersect the interval of travel times with each section. No
    // substeps, even for an accelerated clock. Whatever passes the last
    // dry cell enters standing water and leaves the moving inventory.
    fn send(&mut self, path: &[Step], first: usize, mut tail: f64, mut pulse: Pulse) -> f64 {
        for (i, step) in path.iter().enumerate().skip(first) {
            let time = step.length / step.speed(pulse.head);
            if tail >= time {
                tail -= time;
                continue;
            }
            if self.cells.len() <= i {
                self.cells.resize(i + 1, Section::default());
            }
            let start = tail / time;
            let remaining = time - tail;
            if pulse.seconds <= remaining {
                self.cells[i].receive(
                    pulse.volume,
                    pulse.head,
                    start,
                    (tail + pulse.seconds) / time,
                );
                return 0.;
            }
            let here = pulse.volume * (remaining / pulse.seconds);
            self.cells[i].receive(here, pulse.head, start, 1.);
            pulse.volume -= here;
            pulse.seconds -= remaining;
            tail = 0.;
        }
        pulse.volume
    }
}

// The first trace of standing water cannot submerge a fast incoming
// sheet. Transfer at the critical depth for its unit-width flux, or
// at the bottom of the bowl if the slope has run out.
fn critical_depth(head: f64) -> f64 {
    head * (2. / 3.)
}

pub(super) fn exposed(path: &[Step], level: f64, head: f64) -> usize {
    path.partition_point(|step| step.bed + critical_depth(head) > level)
        .min(path.len().saturating_sub(1))
}

#[derive(Clone, Copy, Default)]
pub(super) struct Pulse {
    /// Water admitted over the crest in m³.
    pub volume: f64,
    /// Duration of the admitted discharge in seconds.
    pub seconds: f64,
    /// Total head over the crest in metres.
    pub head: f64,
}

impl Step {
    pub(super) fn speed(&self, head: f64) -> f64 {
        let critical = critical_depth(head);
        let initial = GRAVITY * critical;
        if self.fall <= 0. || self.distance <= 0. || critical <= 0. {
            return (initial + 2. * GRAVITY * self.fall).sqrt();
        }
        // Wide sheet, smooth bed. The hydraulic diameter is 4d, so
        // Re = 4q/nu is unchanged as a free overflow accelerates.
        // Match laminar film resistance to the turbulent smooth wall.
        let q = critical * initial.sqrt();
        let re = 4. * q / 1e-6;
        let f = (96. / re).max(0.3164 / re.sqrt().sqrt());
        // Average grade to this station. For w = u^2 the Darcy-Weisbach
        // balance gives dw/dx = 2g S - f w^(3/2)/(4q). Linearise the
        // factor (1-r^3)/(1-r^2) at the middle speed ratio for this
        // reach, then relax exponentially toward uniform flow.
        let potential = 2. * GRAVITY * self.fall;
        let steady = (4. * q * potential / (f * self.distance)).cbrt();
        if steady <= 0. {
            return 0.;
        }
        let start = initial.sqrt() / steady;
        let finish = ((initial + potential).sqrt() / steady).min(1.);
        let r = f64::midpoint(start, finish);
        let factor = 1. + r * r / (1. + r);
        let limit = steady * steady;
        let blend = -(-factor * potential / limit).exp_m1();
        (initial + blend * (limit - initial))
            .min(initial + potential)
            .sqrt()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sheet_speed_tracks_short_step_integration_of_bed_drag() {
        // Compare with small midpoint steps in u². Include laminar films,
        // turbulent channels, adverse initial speeds and steep drops.
        for head in [0.002_f64, 0.02, 0.2, 0.9] {
            for (grade, distance) in [(0.01_f64, 1.), (0.12, 3.), (0.5, 12.)] {
                let step = Step {
                    cell: 0,
                    neighbour: 0,
                    share: 0.,
                    direction: [1., 0.],
                    bed: 0.,
                    fall: grade * distance,
                    length: 1.,
                    distance,
                };
                let d = 2. * head / 3.;
                let mut w = GRAVITY * d;
                let q = d * w.sqrt();
                let re = 4e6 * q;
                let f = (96. / re).max(0.3164 * re.powf(-0.25));
                let force = |w: f64| 2. * GRAVITY * grade - f * w.powf(1.5) / (4. * q);
                let dx = distance / 16384.;
                for _ in 0..16384 {
                    w += dx * force(w + 0.5 * dx * force(w));
                }
                let actual = step.speed(head);
                assert!(
                    (actual / w.sqrt() - 1.).abs() < 0.02,
                    "{head} {grade}: {actual} vs {}",
                    w.sqrt()
                );
            }
        }
    }
}
