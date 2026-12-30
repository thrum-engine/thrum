//! One hydraulic column. The air above the water carries no liquid mass.
use crate::GRAVITY as G;

#[derive(Clone, Copy, Default, Debug)]
pub(super) struct Column {
    pub(super) bed: f64,
    pub(super) h: f64,
    pub(super) q: f64,
    pub(super) air: f64,
    // Relative closing speed carried with the venting void.
    pub(super) closing: f64,
}
impl Column {
    pub(super) fn u(self) -> f64 {
        if self.h > 0.00001 {
            self.q / self.h
        } else {
            0.0
        }
    }
    pub(super) fn speed(self) -> f64 {
        self.u().abs() + (G * self.h).sqrt()
    }
    pub(super) fn over(self, bed: f64) -> Self {
        let h = (self.bed + self.h - bed).max(0.0);
        Self {
            bed,
            h,
            q: h * self.u(),
            ..self
        }
    }
    // Per unit density and plan area. The time-independent bed term
    // g b²/2 makes a motionless lake at zero datum exactly zero.
    pub(super) fn mechanical(self) -> f64 {
        f64::midpoint(self.q * self.u(), G * (self.h + self.bed).powi(2))
    }
    pub(super) fn work(self) -> f64 {
        self.q * (0.5 * self.u().powi(2) + G * (self.h + self.bed))
    }
}
