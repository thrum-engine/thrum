//! The kind of air entrained and the solved motion at the instant of entry.

/// Splash includes surface skims and unresolved strikes. When the
/// solver knows the body passed through with no ventilation, it can
/// rule out a deep cloud without suppressing spray or surface waves.
#[derive(Clone, Copy)]
pub(in crate::interaction) enum Intake {
    Splash,
    Wetted,
    Pocket(Descent),
}

/// Continue the body's downward motion only until the neck closes.
/// In the short interval after leaving the entry solver use quadratic
/// drag, with the loss per metre inferred from the solved crossing.
#[derive(Clone, Copy)]
pub(in crate::interaction) struct Descent {
    pub(super) level: f64,
    pub(super) velocity: [f64; 3],
    pub(super) drag: f64,
}

impl Descent {
    pub(in crate::interaction) fn new(entry: &thrum_water_model::WaterEntry, t: f64) -> Self {
        let first = entry.at(0.);
        let last = entry.last();
        let now = entry.at(t);
        let travel = first.centre[1] - last.centre[1];
        let ratio = first.velocity[1] / last.velocity[1].min(-0.001);
        let drag = ratio.max(1.).ln() / travel.max(0.001);
        Self {
            level: now.centre[1],
            velocity: now.velocity,
            drag,
        }
    }

    pub(super) fn elapsed(self, t: f64) -> f64 {
        // u' = -k u² integrates to log(1+k u0 t)/k metres.
        let rate = self.drag * (-self.velocity[1]).max(0.);
        if rate <= 1e-6 {
            t
        } else {
            (rate * t).ln_1p() / rate
        }
    }

    pub(super) fn depth(self, t: f64, surface: f64) -> f64 {
        surface - self.level - self.elapsed(t) * self.velocity[1]
    }
}
