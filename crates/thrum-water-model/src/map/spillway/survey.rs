//! Survey once, before the clock runs. Intersect the downhill direction
//! with a transverse grid line. A streamline can pass between centres
//! without snapping its entire discharge to either one.
use crate::Bed;

pub(super) struct Step {
    pub cell: usize,
    pub neighbour: usize,
    pub share: f64,
    pub direction: [f64; 2],
    pub bed: f64,
    pub fall: f64,
    pub length: f64,
    pub distance: f64,
}

pub(super) struct Strip {
    pub(super) crest: f64,
    pub paths: [Vec<Step>; 2],
}

struct Site {
    cell: usize,
    point: [f64; 2],
    height: f64,
    neighbour: usize,
    share: f64,
}

impl Site {
    fn centre(bed: &Bed, cell: usize) -> Self {
        Self {
            cell,
            point: bed.point(cell),
            height: bed.heights[cell],
            neighbour: cell,
            share: 0.,
        }
    }

    fn next(&self, bed: &Bed, sides: &[bool]) -> Option<Self> {
        let [x, z] = self.point;
        let s = bed.spacing;
        let downhill = |i: usize| {
            let width = bed.size[0];
            (i % width).abs_diff(self.cell % width) <= 1
                && (i / width).abs_diff(self.cell / width) <= 1
                && sides[i] == sides[self.cell]
                && bed.heights[i] < self.height
                && bed.heights[i] < bed.heights[self.cell]
                && bed.reaches(
                    self.cell,
                    bed.connection(self.cell, i),
                    bed.heights[self.cell],
                )
        };
        let slope = |i: usize| {
            let [u, v] = bed.point(i);
            (self.height - bed.heights[i]) / (x - u).hypot(z - v)
        };
        // At a turn, wall or narrow groove use a connected downhill
        // centre. Strict descent bounds the survey even on a flat bed.
        let fallback = bed
            .adjacent(self.cell)
            .filter(|&i| downhill(i))
            .max_by(|&a, &b| slope(a).total_cmp(&slope(b)))?;
        let half = s * 0.5;
        let h = |u, v| bed.height([u, v]).unwrap_or(self.height);
        let downhill_axis = [
            h(x - half, z) - h(x + half, z),
            h(x, z - half) - h(x, z + half),
        ];
        let axis = usize::from(downhill_axis[1].abs() > downhill_axis[0].abs());
        if downhill_axis[axis].abs() < 1e-12 {
            return Some(Self::centre(bed, fallback));
        }
        let other = 1 - axis;
        let mut target = bed.point(self.cell);
        target[axis] += s * downhill_axis[axis].signum();
        let delta = target[axis] - self.point[axis];
        target[other] = self.point[other] + delta * downhill_axis[other] / downhill_axis[axis];
        Some(
            self.line(bed, target, downhill)
                .unwrap_or_else(|| Self::centre(bed, fallback)),
        )
    }

    fn line(&self, bed: &Bed, point: [f64; 2], downhill: impl Fn(usize) -> bool) -> Option<Self> {
        let mut samples = bed.weights(point)?.into_iter().filter(|&(_, w)| w > 1e-10);
        let (a, t) = samples.next()?;
        let (b, u) = samples.next().unwrap_or((a, 0.));
        if samples.next().is_some() || !downhill(a) || !downhill(b) {
            return None;
        }
        let step = (point[0] - self.point[0]).hypot(point[1] - self.point[1]);
        if step > bed.spacing * std::f64::consts::SQRT_2 {
            return None;
        }
        let (cell, neighbour, share) = if t >= u { (a, b, u) } else { (b, a, t) };
        Some(Self {
            cell,
            point,
            height: bed.heights[cell] * (1. - share) + bed.heights[neighbour] * share,
            neighbour,
            share,
        })
    }
}

impl Strip {
    pub(super) fn survey(bed: &Bed, sill: f64, faces: [usize; 2], sides: &[bool]) -> Self {
        let paths = std::array::from_fn(|side| {
            let mut here = Site::centre(bed, faces[side]);
            let mut from = bed.point(faces[1 - side]);
            let mut run = Vec::new();
            let mut distance = 0.;
            loop {
                let delta = [here.point[0] - from[0], here.point[1] - from[1]];
                let length = delta[0].hypot(delta[1]);
                if here.height < sill {
                    distance += length;
                }
                run.push(Step {
                    cell: here.cell,
                    neighbour: here.neighbour,
                    share: here.share,
                    bed: here.height,
                    fall: (sill - here.height).max(0.),
                    length,
                    distance,
                    direction: delta.map(|d| d / length),
                });
                let Some(next) = here.next(bed, sides) else {
                    break;
                };
                from = here.point;
                here = next;
            }
            run
        });
        Self { crest: sill, paths }
    }
}
