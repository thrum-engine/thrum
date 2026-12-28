//! An energy account for measured stages and velocities, on the same
//! scale as the whitewater term in the steady river solver.
use super::{join, root};
use crate::{Bed, Chop, FlowSample, GRAVITY, WATER_DENSITY, WaterError};

fn invalid() -> WaterError {
    WaterError::new(
        "survey",
        "expected finite levels, velocities and bed roughness for a flow survey",
    )
}

impl FlowSample {
    /// Estimate breaking power in W/m² for this survey. Supply a uniform
    /// Manning roughness and the chop model used for the reach. Run once
    /// per gauge sample. Keep the solver's own losses on a solved river.
    ///
    /// Transport at a wet face is the mean of adjoining depth times
    /// velocity. Count the decrease of elevation plus kinetic head where
    /// the water arrives. Reserve ordinary bed friction for chop. This is
    /// an estimate from the observed flow, not a reconstruction of jumps.
    ///
    /// # Errors
    /// Wrong grid size, invalid observations or unrepresentable power
    /// leave the existing loss unchanged.
    pub fn estimate_loss(&mut self, bed: &Bed, manning: f64, chop: Chop) -> Result<(), WaterError> {
        let n = bed.heights().len();
        let (_, dx, [width, _]) = bed.lattice();
        let cap = chop.slope_cap();
        if self.levels.len() != n
            || self.currents.len() != n
            || !manning.is_finite()
            || manning < 0.
            || !cap.is_finite()
            || cap < 0.
            || !chop.height.is_finite()
            || chop.height <= 0.
        {
            return Err(invalid());
        }
        let mut transport = Vec::with_capacity(n);
        let mut velocity_head = Vec::with_capacity(n);
        let mut friction = Vec::with_capacity(n);
        for (i, &height) in bed.heights().iter().enumerate() {
            let d = self.levels[i] - height;
            let [u, v] = self.currents[i];
            let speed = u.hypot(v);
            if !d.is_finite() || !speed.is_finite() || (d <= 0. && speed > 0.) {
                return Err(invalid());
            }
            let q = speed * d.max(0.);
            let head = speed * speed / (2. * GRAVITY);
            let slope = if q > 0. {
                (manning * speed).powi(2) / d.powf(4. / 3.)
            } else {
                0.
            };
            if !q.is_finite() || !head.is_finite() || slope.is_nan() {
                return Err(invalid());
            }
            transport.push([u * d.max(0.), v * d.max(0.)]);
            velocity_head.push(head);
            friction.push(q * slope.min(cap));
        }

        let mut parent: Vec<_> = (0..n).collect();
        let mut work = vec![0.; n];
        let wet = |i: usize| self.levels[i] > bed.heights()[i];
        let mut face = |i: usize, j: usize, axis: usize| {
            if !wet(i) || !wet(j) {
                return;
            }
            let rate = 0.5 * transport[i][axis] + 0.5 * transport[j][axis];
            if rate == 0. {
                return;
            }
            join(&mut parent, i, j);
            let head = (self.levels[i] - self.levels[j]) + (velocity_head[i] - velocity_head[j]);
            let receiver = if rate > 0. { j } else { i };
            work[receiver] += rate * head / dx;
        };
        for i in 0..n {
            if i % width != 0 {
                face(i - 1, i, 0);
            }
            if i >= width {
                face(i - width, i, 1);
            }
        }

        // A measured velocity field need not satisfy the momentum
        // equation. An acceleration paid for upstream cannot also supply
        // foam downstream. Limit all positive losses in a connected flow
        // to its net head drop, with no transfer across dry banks.
        let mut power = vec![[0.; 2]; n];
        for (i, &w) in work.iter().enumerate() {
            let p = &mut power[root(&mut parent, i)];
            p[0] += w;
            p[1] += w.max(0.);
            if !p[0].is_finite() || !p[1].is_finite() {
                return Err(invalid());
            }
        }
        for (i, w) in work.iter_mut().enumerate() {
            let [net, total] = power[root(&mut parent, i)];
            let scale = if total > 0. {
                (net / total).clamp(0., 1.)
            } else {
                0.
            };
            *w = WATER_DENSITY * GRAVITY * (*w * scale - friction[i]).max(0.);
            if !w.is_finite() {
                return Err(invalid());
            }
        }
        self.loss = work;
        Ok(())
    }
}
