//! Fit a transport field to known depths. This does not predict water levels.

use crate::WaterError;

mod loss;
mod pressure;

#[cfg(test)]
mod tests;

/// Depth-averaged [x, z] velocities in m/s for a surveyed channel with
/// a prescribed discharge (m³/s towards +z, negative to reverse).
///
/// Supply nonnegative depths in metres at the centres of square cells,
/// row-major, x fastest. Both x edges are walls. The z ends are open.
/// Every transverse section carries the given discharge, including
/// where the channel divides. Dry cells carry none. Prepare per survey,
/// before sampling or interpolating stages.
///
/// This is a minimum-resistance estimate for uniform roughness. Use the
/// shallow-water solver to predict levels, hydraulic jumps and losses.
///
/// # Errors
/// Returns an error for an invalid grid or discharge, a blocked channel
/// with nonzero discharge, an unrepresentable result or a fit that does
/// not converge within the iteration budget.
pub fn survey_current(
    [width, rows]: [usize; 2],
    spacing: f64,
    depth: &[f64],
    discharge: f64,
) -> Result<Vec<[f64; 2]>, WaterError> {
    if depth.is_empty()
        || width.checked_mul(rows) != Some(depth.len())
        || !spacing.is_finite()
        || spacing <= 0.
        || !discharge.is_finite()
        || depth.iter().any(|d| !d.is_finite() || *d < 0.)
    {
        return Err(WaterError::new(
            "survey",
            "expected a depth grid, spacing and finite discharge",
        ));
    }
    let mut velocity = vec![[0.; 2]; depth.len()];
    if discharge == 0. {
        return Ok(velocity);
    }
    let corners = Corners::new(width, rows, depth)?;
    let psi = corners.stream_function(depth)?;
    for (i, (&d, v)) in depth.iter().zip(&mut velocity).enumerate() {
        if d > 0. {
            let [a, b, c, e] = corners.cell(i).map(|p| psi[p]);
            // Signed transport on each face is a difference of two
            // corners. The four differences sum to zero. At each centre
            // take the mean of the opposing faces and divide by area.
            let scale = 0.5 * (discharge / spacing) / d;
            *v = [((a - c) + (b - e)) * scale, ((b - a) + (e - c)) * scale];
            if v.iter().any(|x| !x.is_finite()) {
                return Err(WaterError::new("survey", "unrepresentable current"));
            }
        }
    }
    Ok(velocity)
}

// A stream function lives on corners. Its value is constant along each
// impermeable boundary. Join all corners of each dry cell, including
// point contacts so two pools cannot exchange water across a vertex.
struct Corners {
    width: usize,
    index: Vec<usize>,
    count: usize,
}

fn root(parent: &mut [usize], mut p: usize) -> usize {
    while p != parent[p] {
        parent[p] = parent[parent[p]];
        p = parent[p];
    }
    p
}

fn join(parent: &mut [usize], a: usize, b: usize) {
    let a = root(parent, a);
    let b = root(parent, b);
    parent[a.max(b)] = a.min(b);
}

impl Corners {
    fn new(width: usize, rows: usize, depth: &[f64]) -> Result<Self, WaterError> {
        let pitch = width + 1;
        let mut parent: Vec<_> = (0..pitch * (rows + 1)).collect();
        for j in 1..=rows {
            join(&mut parent, 0, j * pitch);
            join(&mut parent, width, j * pitch + width);
        }
        for (i, &d) in depth.iter().enumerate() {
            if d == 0. {
                let p = i + i / width;
                for q in [p + 1, p + pitch, p + pitch + 1] {
                    join(&mut parent, p, q);
                }
            }
        }
        let right = root(&mut parent, width);
        if right == 0 {
            return Err(WaterError::new(
                "survey",
                "dry land blocks the requested discharge",
            ));
        }
        // Compact before iterating. Only wet corners and islands have
        // unknown values. The two fixed banks have indices zero and one.
        let mut index = vec![usize::MAX; parent.len()];
        index[0] = 0;
        index[right] = 1;
        let mut count = 2;
        for i in 0..index.len() {
            let r = root(&mut parent, i);
            if index[r] == usize::MAX {
                index[r] = count;
                count += 1;
            }
            index[i] = index[r];
        }
        Ok(Self {
            width,
            index,
            count,
        })
    }

    fn cell(&self, i: usize) -> [usize; 4] {
        let p = i + i / self.width;
        let q = p + self.width + 1;
        [p, p + 1, q, q + 1].map(|n| self.index[n])
    }

    // Minimise the sum of squared face transports divided by local
    // conveyance. A straight strip then takes flux proportional to
    // depth^(5/3), and an island has one unknown for the whole perimeter.
    fn stream_function(&self, depth: &[f64]) -> Result<Vec<f64>, WaterError> {
        let mut edges = vec![Vec::new(); self.count];
        for (i, &d) in depth.iter().enumerate() {
            if d == 0. {
                continue;
            }
            let weight = d.powf(-5. / 3.);
            let [a, b, c, e] = self.cell(i);
            for (p, q) in [(a, b), (c, e), (a, c), (b, e)] {
                if p != q {
                    if p >= 2 {
                        edges[p].push((q, weight));
                    }
                    if q >= 2 {
                        edges[q].push((p, weight));
                    }
                }
            }
        }
        let mut neighbours = Vec::new();
        let mut rows = Vec::with_capacity(self.count - 2);
        for links in edges.into_iter().skip(2) {
            let sum = links.iter().map(|(_, w)| w).sum::<f64>();
            if sum <= 0. || !sum.is_finite() {
                return Err(WaterError::new("survey", "unrepresentable conveyance"));
            }
            let start = neighbours.len();
            neighbours.extend(links);
            rows.push((start..neighbours.len(), 1. / sum));
        }

        // Diagonally preconditioned conjugate gradients. Shallow strips
        // can be several orders of magnitude stiffer than the main stem.
        // Fixed order on the compact graph. The two boundary entries
        // stay fixed in psi and zero in every search direction.
        let apply = |x: &[f64], out: &mut [f64]| {
            for (p, (span, _)) in (2..).zip(&rows) {
                out[p] = neighbours[span.clone()]
                    .iter()
                    .map(|&(q, w)| w * (x[p] - x[q]))
                    .sum();
            }
        };
        let mut psi = vec![0.5; self.count];
        psi[0] = 0.;
        psi[1] = 1.;
        let mut gradient = vec![0.; self.count];
        apply(&psi, &mut gradient);
        let mut direction = vec![0.; self.count];
        let mut product = vec![0.; self.count];
        let mut previous = 1.;
        for _ in 0..2048 {
            let mut norm = 0.;
            let mut change = 0.0_f64;
            for (p, &(_, inverse)) in (2..).zip(&rows) {
                let r = gradient[p] * inverse;
                change = change.max(r.abs());
                norm += gradient[p] * r;
            }
            if change < 1.0e-12 {
                return Ok(psi);
            }
            let beta = norm / previous;
            for (p, &(_, inverse)) in (2..).zip(&rows) {
                direction[p] = beta * direction[p] - gradient[p] * inverse;
            }
            apply(&direction, &mut product);
            let curvature = direction
                .iter()
                .zip(&product)
                .map(|(a, b)| a * b)
                .sum::<f64>();
            if !curvature.is_finite() || curvature <= 0. {
                break;
            }
            let step = norm / curvature;
            for p in 2..self.count {
                psi[p] += step * direction[p];
                gradient[p] += step * product[p];
            }
            previous = norm;
        }
        Err(WaterError::new("survey", "current did not converge"))
    }
}
