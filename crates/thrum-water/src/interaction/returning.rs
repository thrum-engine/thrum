//! Land the water ejected by a collapsing cavity. Integrating between
//! successive times avoids making a string of point splashes at low tick
//! rates. Committed entries alone can leave a later pressure source.
use super::Kick;
use std::f64::consts::PI;
use thrum_water_model::{GRAVITY, Impulse, WATER_DENSITY};

#[derive(Clone, Copy)]
struct Jet {
    entry: Impulse,
    remaining: f64,
    radius: f64,
    first: f64,
    span: f64,
    tip: f64,
    scale: f64,
    cap: f64,
}

fn smooth(t: f64) -> f64 {
    let a = t.clamp(0., 1.);
    a * a * (3. - 2. * a)
}

impl Jet {
    fn from_entry(kick: &Kick) -> Option<Self> {
        if kick.cavity <= 0. {
            return None;
        }
        let entry = kick.impulse;
        let r = f64::from(kick.cavity);
        // Same launch as foam/impact_launch.wgsl and foam/cavity.wgsl.
        let mass = (0.5 * entry.vertical / kick.work_j * entry.vertical)
            .min(WATER_DENSITY * 2. * PI / 3. * entry.radius.max(0.02).powi(3));
        let launch = (kick.work_j / mass.max(0.0001)).sqrt().min(8.);
        let time = (r / GRAVITY).sqrt();
        let wet = smooth((r - 0.009) / 0.036) * smooth((launch / (GRAVITY * time) - 1.) / 1.45);
        if wet < 0.004 {
            return None;
        }
        let head = (0.67 * launch).min(3.65 * GRAVITY * time);
        let delay = 1.86 * time;
        let rate = (1.4 * GRAVITY).max(head / (2.9 * time));
        let emission = head / rate;
        let flight = 2. * head / GRAVITY;
        let scale = wet * WATER_DENSITY * PI * r.powi(2) * emission * head.powi(2);
        // The small leading cap is an ellipsoid, slightly faster than
        // the first water in the column.
        let cap =
            wet * WATER_DENSITY * 4. * PI / 3. * (0.107 * r).powi(2) * (0.145 * r) * (1.066 * head);
        Some(Self {
            entry,
            remaining: f64::from(kick.remaining.unwrap_or_default()),
            radius: r,
            first: delay + emission,
            span: flight - emission,
            tip: delay + 1.066 * flight,
            scale,
            cap,
        })
    }

    // Write p = u / head. At s = (1 - p) * emission the nozzle
    // radius is r*(0.61 - 0.44*p). Arrival s + 2*u/g is linear in p.
    // Integrate momentum rho*A*u² ds using the exact antiderivative.
    fn column(&self, p: f64) -> f64 {
        self.scale * p.powi(3) * (0.61 * 0.61 / 3. + p * (0.44 * 0.44 / 5. * p - 0.61 * 0.44 / 2.))
    }

    fn matches(&self, hit: &Kick) -> bool {
        self.entry.id == hit.impulse.id && self.entry.tick == hit.impulse.tick
    }

    fn initial(&self) -> f64 {
        self.entry.vertical - (self.column(1.) + self.cap)
    }

    #[expect(
        clippy::cast_precision_loss,
        reason = "only the two-second flight is converted"
    )]
    fn age(&self, tick: u64, dt: f64) -> f64 {
        (tick.saturating_sub(self.entry.tick) as f64 + self.remaining) * dt
    }

    fn landing(&self, tick: u64, dt: f64) -> Option<Kick> {
        let start = self.age(tick.saturating_sub(1), dt);
        let end = self.age(tick, dt);
        if end <= self.first || start >= self.tip {
            return None;
        }
        let at = |t: f64| self.column(((t - self.first) / self.span).clamp(0., 1.));
        let cap = start < self.tip && self.tip <= end;
        let vertical = at(end) - at(start) + if cap { self.cap } else { 0. };
        if vertical <= 0. {
            return None;
        }
        // Scatter the returning column over its base. The last drop on
        // its own lands in a smaller spot. No recursive crown or jet.
        let width = if cap && start >= self.first + self.span {
            0.16
        } else {
            0.61
        };
        let hit = Impulse {
            tick,
            vertical,
            radius: (width * self.radius).max(0.02),
            ..self.entry
        };
        Some(Kick::impact(hit, 0.))
    }
}

/// Keep at most one tick's impulse budget in flight. Reserve the same
/// split for every spatial level, but start a flight only when the near
/// solve admits the entry and the frame is submitted.
#[derive(Default)]
pub(super) struct Returns {
    flying: Vec<Jet>,
    staged: Vec<Jet>,
}

impl Returns {
    pub(super) fn stage<'a>(
        &mut self,
        hits: impl Iterator<Item = &'a Kick>,
        limit: u32,
        tick: u64,
        dt: f64,
    ) {
        self.staged.clear();
        let spare = (limit as usize).saturating_sub(self.flying.len());
        // A short unresolved flight in a hitch deposits all its momentum
        // at entry, as does a burst beyond the in-flight budget.
        self.staged.extend(
            hits.filter_map(Jet::from_entry)
                .filter(|jet| jet.age(tick, dt) <= jet.first)
                .take(spare),
        );
    }

    pub(super) fn vertical(&self, hit: &Kick) -> f64 {
        if hit.cavity > 0.
            && let Some(jet) = self.staged.iter().find(|j| j.matches(hit))
        {
            return jet.initial();
        }
        hit.impulse.vertical
    }

    pub(super) fn arrivals(&self, tick: u64, dt: f64) -> impl Iterator<Item = Kick> + Clone {
        self.flying
            .iter()
            .filter_map(move |jet| jet.landing(tick, dt))
    }

    pub(super) fn submit(&mut self, admitted: &[Kick], tick: u64, dt: f64, reset: bool) {
        if reset {
            self.flying.clear();
            self.staged.clear();
            return;
        }
        self.flying.retain(|jet| jet.age(tick, dt) < jet.tip);
        self.flying.extend(
            self.staged
                .drain(..)
                .filter(|jet| admitted.iter().any(|hit| jet.matches(hit))),
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::interaction::{Limits, Mailbox};

    fn sphere() -> Kick {
        let input = Mailbox::new(Limits::default(), false, None);
        let hit = Impulse {
            id: 12,
            tick: 1,
            place: [0., 0.],
            radius: 0.224,
            vertical: 195.,
        };
        input.post_sphere_entry(hit, 958., 0.224);
        input.pages.lock().expect("pages").impulses[&1].impulses[0]
    }

    #[test]
    fn column_and_tip_land_once_and_conserve_entry_impulse() {
        let hit = sphere();
        for hz in [30_u32, 60, 90, 120, 240] {
            let dt = 1. / f64::from(hz);
            let mut queue = Returns::default();
            queue.stage([&hit].into_iter(), 1, 1, dt);
            let initial = queue.vertical(&hit);
            assert!((164. ..166.).contains(&initial));
            queue.submit(&[hit], 1, dt, false);
            let mut total = initial;
            let mut arrivals = Vec::new();
            for tick in 2..=2 * u64::from(hz) {
                for water in queue.arrivals(tick, dt) {
                    assert_eq!(water.cavity, 0.);
                    assert_eq!(water.work_j, 0.);
                    assert!(water.impulse.vertical > 0.);
                    total += water.impulse.vertical;
                    arrivals.push((tick, water.impulse));
                }
                queue.submit(&[], tick, dt, false);
            }
            assert!(queue.flying.is_empty());
            assert!((total - hit.impulse.vertical).abs() < 1e-10);
            let time = |t: u64| f64::from(u32::try_from(t - 1).expect("short flight")) * dt;
            let &(first, column) = arrivals.first().expect("column");
            let &(last, cap) = arrivals.last().expect("tip");
            assert!((0.60..0.62 + dt).contains(&time(first)));
            assert!((1.28..1.29 + dt).contains(&time(last)));
            assert!(cap.radius < column.radius && cap.vertical < 0.4);
        }
    }

    #[test]
    fn airborne_water_is_bounded_and_only_follows_an_admitted_strike() {
        let hit = sphere();
        let mut queue = Returns::default();
        let dt = 1. / 60.;
        queue.stage([&hit].into_iter(), 0, 1, dt);
        assert_eq!(queue.vertical(&hit), hit.impulse.vertical);
        queue.stage([&hit].into_iter(), 1, 1, dt);
        // Throw away this recording and submit a frame without the hit.
        queue.stage([].into_iter(), 1, 1, dt);
        queue.submit(&[], 1, dt, false);
        assert!(queue.flying.is_empty());
        queue.stage([&hit].into_iter(), 1, 1, dt);
        queue.submit(&[], 1, dt, false);
        assert!(queue.flying.is_empty());
        queue.stage([&hit].into_iter(), 1, 1, dt);
        queue.submit(&[hit], 1, dt, false);
        assert_eq!(queue.arrivals(58, dt).count(), 1);
        queue.submit(&[], 10, dt, true);
        assert!(queue.flying.is_empty());
    }
}
