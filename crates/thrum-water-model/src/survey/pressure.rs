//! Local changes to a level survey where the current turns or slows.
use crate::{Bed, FlowSample, GRAVITY, WaterError};

struct Face {
    a: usize,
    b: usize,
    drop: f64,
    penalty: f64,
    bound: [f64; 2],
    transfer: f64,
}

impl Face {
    // The target slope is balanced when the two height changes
    // differ by drop − penalty × transfer. Moving one extra metre
    // changes that residual by 2 + penalty. Clip the single exchange
    // against both depths so neither end can spend water twice.
    fn shift(&mut self, z: &mut [f64]) {
        let step = (self.drop + z[self.b] - z[self.a] - self.penalty * self.transfer)
            / (2. + self.penalty);
        let forward = (self.bound[0] - z[self.a])
            .min(self.bound[1] + z[self.b])
            .max(0.);
        let back = (self.bound[1] - z[self.b])
            .min(self.bound[0] + z[self.a])
            .max(0.);
        let step = step.clamp(-back, forward);
        self.transfer += step;
        z[self.a] += step;
        z[self.b] -= step;
    }
}

impl FlowSample {
    /// Recover local pressure variations from the fitted currents of
    /// a coarse stage survey. Skip this step if levels already resolve
    /// the fronts and shoulders of obstacles. Apply once, before
    /// assigning wave gains and estimating breaking losses.
    ///
    /// Redistributes water only across wet faces, keeping transport
    /// fixed. It cannot change which cells are wet or locate a jump.
    ///
    /// # Errors
    /// A mismatched grid, invalid sample or unrepresentable result
    /// leaves the survey unchanged.
    pub fn fit_pressure(&mut self, bed: &Bed) -> Result<(), WaterError> {
        let (_, dx, [width, _]) = bed.lattice();
        let n = bed.heights().len();
        let err = || WaterError::new("survey", "invalid local pressure fit");
        if self.levels.len() != n || self.currents.len() != n {
            return Err(err());
        }
        let depth = |i: usize| self.levels[i] - bed.heights()[i];
        let mut wet = Vec::new();
        for (i, &[x, z]) in self.currents.iter().enumerate() {
            let d = depth(i);
            if !d.is_finite() || !(x * x + z * z).is_finite() || (d <= 0. && (x != 0. || z != 0.)) {
                return Err(err());
            }
            if d > 0. {
                wet.push(i);
            }
        }

        // Head gradient times spacing, (u · grad)u dx/g. A bank
        // stops normal motion, but the flow can slide along it.
        let mut gradients = vec![[0.; 2]; n];
        for &i in &wet {
            let at = self.currents[i];
            for (k, stride) in [1, width].into_iter().enumerate() {
                let read = |j: usize| {
                    if j >= n || (k == 0 && j / width != i / width) {
                        return at;
                    }
                    if depth(j) > 0. {
                        return self.currents[j];
                    }
                    let mut edge = at;
                    edge[k] = 0.;
                    edge
                };
                let low = read(i.wrapping_sub(stride));
                let high = read(i + stride);
                for axis in 0..2 {
                    gradients[i][axis] += at[k] * (high[axis] - low[axis]) / (2. * GRAVITY);
                }
            }
        }
        let mut faces = Vec::with_capacity(wet.len() * 2);
        for &a in &wet {
            for (axis, b) in [a + 1, a + width].into_iter().enumerate() {
                if b >= n || (axis == 0 && b % width == 0) || depth(b) <= 0. {
                    continue;
                }
                let scale = depth(a).min(depth(b));
                let drop = gradients[a][axis].midpoint(gradients[b][axis]);
                if !drop.is_finite() {
                    return Err(err());
                }
                let penalty = (dx / scale).powi(2);
                if penalty.is_finite() {
                    faces.push(Face {
                        a,
                        b,
                        drop,
                        penalty,
                        bound: [0.25 * depth(a), 0.25 * depth(b)],
                        transfer: 0.,
                    });
                }
            }
        }
        // Minimise the error in the momentum gradient while keeping
        // the long surveyed slope. Penalise height changes over one
        // local depth. One bounded transfer per shared face conserves
        // volume and leaves at least three quarters of every depth.
        let mut change = vec![0.; n];
        // Fixed preparation budget. Alternate orders to avoid
        // favouring the downstream end of a chart.
        for _ in 0..10 {
            for face in &mut faces {
                face.shift(&mut change);
            }
            for face in faces.iter_mut().rev() {
                face.shift(&mut change);
            }
        }
        let mut raised = Vec::with_capacity(wet.len());
        for i in wet {
            let level = self.levels[i] + change[i];
            let after = level - bed.heights()[i];
            let v = self.currents[i].map(|u| u * (depth(i) / after));
            if !level.is_finite()
                || !after.is_finite()
                || after <= 0.
                || !v.iter().all(|u| u.is_finite())
            {
                return Err(err());
            }
            raised.push((i, level, v));
        }
        for (i, level, v) in raised {
            self.levels[i] = level;
            self.currents[i] = v;
        }
        Ok(())
    }
}
