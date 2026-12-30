//! A diagnostic partition of resolved mechanical energy. A compressive
//! part of the bore can feed unresolved motion. Neither this moment nor
//! the entrained gas contributes hydraulic head or liquid volume.
use super::column::Column;

#[derive(Clone, Copy, Default)]
struct Energy {
    churn: f64,
    // Moment of the unresolved energy in release position and age.
    released_at: f64,
    age: f64,
}

impl Energy {
    fn specific(self, h: f64) -> f64 {
        if h > 1.0e-5 { self.churn / h } else { 0. }
    }
}

#[derive(Clone, Default)]
struct Cell {
    current: Energy,
    next: Energy,
    balance: f64,
    spent: f64,
}

/// Unresolved energy follows the liquid but cannot change the hydraulic step.
pub(super) struct Roller {
    cells: Vec<Cell>,
}

impl Roller {
    pub(super) fn new(n: usize) -> Self {
        Self {
            cells: vec![Cell::default(); n],
        }
    }

    pub(super) fn valid(&self, i: usize) -> bool {
        let c = self.cells[i].current;
        c.churn.is_finite() && c.released_at.is_finite() && c.age.is_finite()
    }

    // Dissipation accumulates over all substeps of one output interval.
    pub(super) fn begin_interval(&mut self) {
        for cell in &mut self.cells {
            cell.spent = 0.;
        }
    }

    pub(super) fn begin_step(&mut self) {
        for cell in &mut self.cells {
            cell.next = cell.current;
            cell.balance = 0.;
        }
    }

    // Same reconstructed face states, signal speed and mass flux as
    // the liquid. The energy flux is the Lax-Friedrichs entropy flux.
    // The existing unresolved stock is a conservative upwind tracer.
    pub(super) fn exchange(
        &mut self,
        columns: &[Column],
        i: usize,
        pair: [Column; 2],
        speed: f64,
        flux: f64,
        t: f64,
    ) {
        let [a, b] = pair;
        let work = 0.5 * t * (a.work() + b.work() - speed * (b.mechanical() - a.mechanical()));
        self.cells[i].balance -= work;
        self.cells[i + 1].balance += work;
        let donor = i + usize::from(flux < 0.);
        let h = columns[donor].h;
        if h > 1.0e-5 {
            let upstream = self.cells[donor].current;
            let ratio = t * flux / h;
            for (j, sign) in [(i, -1.0), (i + 1, 1.0)] {
                self.cells[j].next.churn += sign * ratio * upstream.churn;
                self.cells[j].next.released_at += sign * ratio * upstream.released_at;
                self.cells[j].next.age += sign * ratio * upstream.age;
            }
        }
    }

    pub(super) fn convert(&mut self, columns: &[Column], next: &[Column], dx: f64, seconds: f64) {
        let mut net = 0.;
        let mut available = 0.;
        for (i, cell) in self.cells.iter_mut().enumerate() {
            let change = columns[i].mechanical() - next[i].mechanical();
            net += change;
            let u = columns[i].u();
            let converging = columns[i.saturating_sub(1)].u() > u
                || u > columns[(i + 1).min(columns.len() - 1)].u();
            cell.balance = if converging {
                (cell.balance + change).max(0.)
            } else {
                0.
            };
            available += cell.balance;
        }
        // Local entropy errors at bed steps can have either sign.
        // Never credit more than the whole closed tank actually lost.
        let share = net.max(0.).min(available) / available.max(1.0e-24);
        for (i, cell) in self.cells.iter_mut().enumerate() {
            let c = &mut cell.next;
            let h = next[i].h;
            let injected = share * cell.balance;
            c.churn = c.churn.max(0.) + injected;
            c.released_at += injected * (i as f64 + 0.5) * dx;
            c.age += seconds * (c.churn - 0.5 * injected);
            // Depth-limited turnover. Exact decay of dk/dt=-k^(3/2)/h
            // at fixed water volume through this substep.
            let before = c.churn;
            if h <= 1.0e-5 {
                c.churn = 0.;
            } else {
                c.churn /= (1. + 0.5 * seconds * c.specific(h).sqrt() / h).powi(2);
            }
            let keep = c.churn / before.max(1.0e-24);
            c.released_at *= keep;
            c.age *= keep;
            cell.spent += before - c.churn;
            cell.current = *c;
        }
    }

    pub(super) fn samples<'a>(
        &'a self,
        columns: &'a [Column],
        n: usize,
        dt: f64,
    ) -> impl Iterator<Item = [f64; 4]> + 'a {
        // Fixed horizontal nodes, matching the foam carrier. The liquid
        // mass in the two half cells determines the mean specific energy.
        (0..=n).map(move |i| {
            let j = i.saturating_sub(1);
            let (a, b) = (self.cells[j].current, self.cells[i].current);
            let h = (columns[j].h + columns[i].h).max(1.0e-5);
            [
                (a.churn + b.churn) / h,
                self.cells[j].spent.midpoint(self.cells[i].spent) / dt,
                (a.released_at + b.released_at) / h,
                (a.age + b.age) / h,
            ]
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{Bore, Node};
    #[test]
    fn roller_spends_no_more_than_the_measured_loss_and_keeps_the_liquid() {
        let top = [Node::new(0., 0., 0.), Node::new(48., 0., 0.)];
        let mut flow = Bore::project(&top, &[0.], &[-1.; 96], 0.5);
        let budget = |b: &Bore| {
            b.cells
                .iter()
                .zip(&b.roller.cells)
                .map(|(c, cell)| c.mechanical() + cell.current.churn)
                .sum::<f64>()
        };
        for c in &mut flow.cells[..48] {
            c.h = 2.;
            c.q = 3.;
        }
        let initial = budget(&flow);
        let mut spent = 0.;
        for _ in 0..96 {
            assert!(flow.advance(0.025));
            spent += flow.roller.cells.iter().map(|c| c.spent).sum::<f64>();
            assert!(budget(&flow) + spent <= initial + 1.0e-9);
            assert!(flow.roller.cells.iter().all(|c| c.current.churn >= 0.));
            assert!((flow.cells.iter().map(|c| c.h).sum::<f64>() - 144.).abs() < 1.0e-9);
        }
        assert!(spent > 0.1);
        assert!(flow.roller.cells.iter().any(|c| c.current.churn > 0.01));
    }
}
