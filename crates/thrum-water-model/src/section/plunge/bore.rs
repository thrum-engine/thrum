//! Conservative depth-integrated flow beyond first contact. The previous
//! potential solution supplies a signed water column and a volume flux —
//! overlapping parts of the lip subtract the air, not the overlying water.
mod roller;
mod surface;
use super::{G, Node};
pub(super) use surface::Surface;

#[derive(Clone, Copy, Default, Debug)]
struct Column {
    bed: f64,
    h: f64,
    q: f64,
    air: f64,
    // Relative closing speed carried with the venting void.
    closing: f64,
    churn: f64,
    // Moment of the unresolved energy in release position and age.
    released_at: f64,
    age: f64,
}
impl Column {
    fn u(self) -> f64 {
        if self.h > 0.00001 {
            self.q / self.h
        } else {
            0.0
        }
    }
    fn speed(self) -> f64 {
        self.u().abs() + (G * self.h).sqrt()
    }
    fn over(self, bed: f64) -> Self {
        let h = (self.bed + self.h - bed).max(0.0);
        Self {
            bed,
            h,
            q: h * self.u(),
            ..self
        }
    }
}
pub(super) struct Bore {
    cells: Vec<Column>,
    dx: f64,
    next: Vec<Column>,
    balance: Vec<f64>,
    spent: Vec<f64>,
    release: [f64; 4],
}
impl Bore {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "nonnegative distance divided by grid spacing within bounded tank"
    )]
    pub(super) fn project(top: &[Node], normal: &[f64], bed: &[f64], dx: f64) -> Self {
        let n = bed.len();
        let mut cells = bed
            .iter()
            .map(|&z| Column {
                bed: z,
                h: -z,
                q: 0.0,
                ..Default::default()
            })
            .collect::<Vec<_>>();
        let mut roof = vec![f64::NEG_INFINITY; n];
        let mut bottom = vec![f64::INFINITY; n];
        let mut relative = vec![0.0; n];
        let mut upper = vec![0.0; n];
        let mut folded = vec![false; n];
        let mut psi = vec![0.0; top.len()];
        for (i, p) in top.windows(2).enumerate() {
            psi[i + 1] = psi[i] - normal[i] * p[0].ds(p[1]);
        }
        let length = n as f64 * dx;
        // The stream function is constant on the connected rigid boundary.
        // Project out the residual at the two ends of the Neumann solve.
        let error = psi[top.len() - 1];
        for (value, p) in psi.iter_mut().zip(top) {
            *value -= error * (p.x / length);
        }
        for (i, p) in top.windows(2).enumerate() {
            let [a, b] = [p[0], p[1]];
            let l = a.x.min(b.x).max(0.0);
            let r = a.x.max(b.x).min(length);
            if l >= r {
                continue;
            }
            let mut k = ((l / dx) as usize).min(n - 1);
            while k < n {
                let left = l.max(k as f64 * dx);
                let right = r.min((k + 1) as f64 * dx);
                if right <= left {
                    break;
                }
                let w = (f64::midpoint(left, right) - a.x) / (b.x - a.x);
                let area = (right - left) * (b.x - a.x).signum() / dx;
                let x = dx * (k as f64 + 0.5);
                if l <= x && x <= r {
                    let elevation = a.y + (b.y - a.y) * ((x - a.x) / (b.x - a.x));
                    let span = a.ds(b);
                    let vertical =
                        (b.y - a.y) * (b.p - a.p) / (span * span) + (b.x - a.x) / span * normal[i];
                    if b.x > a.x {
                        roof[k] = roof[k].max(elevation);
                        if elevation < bottom[k] {
                            bottom[k] = elevation;
                            relative[k] = vertical;
                        }
                    } else {
                        upper[k] = vertical;
                        folded[k] = true;
                    }
                }
                cells[k].h += area * (a.y + w * (b.y - a.y));
                cells[k].q += area * (psi[i] + w * (psi[i + 1] - psi[i]));
                if right >= r {
                    break;
                }
                k += 1;
            }
        }
        // The last free-surface cut can have an enclosed void. Its top
        // is the exposed envelope. Void volume has neither mass nor flux
        // of liquid and cannot increase the hydraulic head.
        for (i, c) in cells.iter_mut().enumerate() {
            // The centre-to-mean difference on an ordinary curved
            // face is not trapped air. Only a return branch encloses it.
            if !folded[i] {
                continue;
            }
            c.air = (roof[i] - c.h - c.bed).max(0.);
            c.closing = c.air * (relative[i] - upper[i]).max(0.);
        }
        Self {
            next: cells.clone(),
            balance: vec![0.; n],
            spent: vec![0.; n],
            release: [0.; 4],
            cells,
            dx,
        }
    }
    pub(super) fn valid(&self) -> bool {
        self.cells.iter().all(|c| {
            c.h >= 0.0
                && c.h.is_finite()
                && c.q.is_finite()
                && c.air.is_finite()
                && c.churn.is_finite()
                && c.released_at.is_finite()
                && c.age.is_finite()
        })
    }
    /// Moments of the air that left the cavity in the last interval.
    /// The sum of the first component across intervals is the lost
    /// void area, independent of how the CFL bound split the step.
    pub(super) fn released(&self) -> [f64; 4] {
        self.release
    }
    pub(super) fn advance(&mut self, mut dt: f64) -> bool {
        self.release = [0.; 4];
        self.spent.fill(0.);
        let mut substeps = 0;
        while dt > 1e-10 {
            substeps += 1;
            if substeps > 128 || !self.valid() {
                return false;
            }
            let speed = self.cells.iter().map(|c| c.speed()).fold(0.0, f64::max);
            let step = dt.min(0.42 * self.dx / speed.max(0.01));
            let t = step / self.dx;
            self.next.copy_from_slice(&self.cells);
            self.balance.fill(0.);
            let n = self.cells.len();
            // The outer walls carry only hydrostatic pressure.
            self.next[0].q += t * 0.5 * G * self.cells[0].h.powi(2);
            self.next[n - 1].q -= t * 0.5 * G * self.cells[n - 1].h.powi(2);
            for i in 0..n - 1 {
                let (l, r) = (self.cells[i], self.cells[i + 1]);
                let floor = l.bed.max(r.bed);
                let (a, b) = (l.over(floor), r.over(floor));
                let s = a.speed().max(b.speed());
                let flux = 0.5 * (a.q + b.q - s * (b.h - a.h));
                let momentum = 0.5
                    * (a.q * a.u() + b.q * b.u() + 0.5 * G * (a.h * a.h + b.h * b.h)
                        - s * (b.q - a.q));
                self.exchange(i, [a, b], s, flux, t);
                let drift = f64::midpoint(a.u(), b.u());
                let donor = if drift >= 0. { l } else { r };
                let air = drift * donor.air;
                let closing = drift * donor.closing;
                self.next[i].closing -= t * closing;
                self.next[i + 1].closing += t * closing;
                self.next[i].air -= t * air;
                self.next[i + 1].air += t * air;
                self.next[i].h -= t * flux;
                self.next[i + 1].h += t * flux;
                self.next[i].q -= t * (momentum + 0.5 * G * (l.h * l.h - a.h * a.h));
                self.next[i + 1].q += t * (momentum + 0.5 * G * (r.h * r.h - b.h * b.h));
            }
            // Resolved cavity closure under gravity. This is a vented
            // approximation, not an equation of state for compressed air.
            for (i, c) in self.next.iter_mut().enumerate() {
                // Vented cavity. Advance the captured relative speed under
                // gravity. Air leaves without changing the amount of water.
                let a0 = c.air.max(1.0e-12);
                let speed = c.closing / a0;
                let a = (c.air - step * (speed + 0.5 * step * G)).max(0.);
                let vent = (c.air - a).max(0.) * self.dx;
                let x = (i as f64 + 0.5) * self.dx;
                let moments = [
                    1.,
                    x,
                    x * x + self.dx * self.dx / 12.,
                    speed + 0.5 * G * step,
                ];
                for (sum, m) in self.release.iter_mut().zip(moments) {
                    *sum += vent * m;
                }
                c.closing = a * (speed + G * step);
                c.air = a;
            }
            self.convert(step);
            std::mem::swap(&mut self.next, &mut self.cells);
            dt -= step;
        }
        self.valid()
    }
}

#[cfg(test)]
mod tests {
    use super::{Bore, Node};
    #[test]
    fn a_fold_transfers_signed_water_and_flux_but_no_air_mass() {
        let top = [(0., 0.), (1., 1.), (3., 1.), (1., 0.5), (3., 0.), (4., 0.)]
            .map(|(x, y)| Node::new(x, y, 0.));
        let flux = 2.3;
        let normal = top
            .windows(2)
            .map(|p| flux * (p[0].y - p[1].y) / p[0].ds(p[1]))
            .collect::<Vec<_>>();
        let mut wave = Bore::project(&top, &normal, &[-3.; 8], 0.5);
        let area = Node::area(&top);
        let stored = |b: &Bore| b.dx * b.cells.iter().map(|p| p.h).sum::<f64>();
        let incoming = 12. + area;
        assert!((stored(&wave) - incoming).abs() < 1e-10);
        assert!(
            (wave.dx * wave.cells.iter().map(|p| p.q).sum::<f64>() - flux * area).abs() < 1e-10
        );
        assert!(wave.cells.iter().any(|c| c.air > 0.25));
        let trapped = wave.dx * wave.cells.iter().map(|q| q.air).sum::<f64>();
        assert!(wave.advance(2.0));
        assert!((wave.released()[0] - trapped).abs() < 1e-10);
        assert!(wave.released()[3] > 0.);
        assert!((stored(&wave) - incoming).abs() < 1e-10);
        assert!(wave.cells.iter().all(|c| c.air < 1e-10));
    }
    #[test]
    fn closing_a_material_loop_keeps_the_signed_water_area() {
        let top = [
            (0., 0.),
            (1., 0.),
            (2., 1.5),
            (4., 2.),
            (6., 1.5),
            (7., 0.),
            (5., 1.1),
            (4., 0.9),
            (3., 0.4),
            (4., 0.),
            (6., 0.),
            (8., 0.),
            (12., 0.),
        ]
        .map(|(x, y)| Node::new(x, y, 0.));
        let v = [Node::default(); 13];
        let contact = super::super::Contact {
            x: 7.,
            y: 0.,
            u: 5.,
            drop: 2.,
            span: 4.,
            stations: [5., 11.],
        };
        let mut bore = Bore::project(&top, &[0.; 12], &[-4.; 12], 1.);
        let mut surface = super::Surface::new(&bore, contact, &top, &v);
        let target = Node::area(&top);
        let air = bore.cells.iter().map(|c| c.air).sum::<f64>();
        assert!(air > 0.);
        let mut vented = 0.;
        let mut last = Vec::new();
        for _ in 0..120 {
            assert!(bore.advance(0.025));
            vented += bore.released()[0];
            last = surface.profile(&bore, 0.025);
            assert!((Node::area(&last) - target).abs() < 1e-10);
            assert_eq!(last[0].x, 0.);
            assert_eq!(last[12].x, 12.);
        }
        assert!((air - vented).abs() < 1e-10);
        assert!(last.windows(2).all(|p| p[0].x < p[1].x));
    }

    #[test]
    fn hydrostatic_pressure_holds_a_lake_above_an_uneven_bed() {
        let top = [Node::new(0., 0., 0.), Node::new(6., 0., 0.)];
        let mut still = Bore::project(&top, &[0.], &[-3., -4., -2., -0.7, -1., -2.], 1.);
        assert!(still.advance(2.));
        assert_eq!(still.released(), [0.; 4]);
        assert!(
            still
                .cells
                .iter()
                .all(|q| q.q.abs() < 1e-12 && (q.h + q.bed).abs() < 1e-12)
        );
    }
}
