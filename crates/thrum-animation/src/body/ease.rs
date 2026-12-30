//! How the gait, the foot locks and the body follow a change over time.

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Damped {
    pub(super) value: f32,
    pub(super) rate: f32,
}

impl Damped {
    /// A critically damped spring's exact step towards `goal` (Holden, "Spring-It-On", 2021).
    pub(super) fn step(self, goal: f32, dt: f32, half_life: f32) -> Self {
        let y = 2.0 * std::f32::consts::LN_2 / half_life;
        let j0 = self.value - goal;
        let j1 = self.rate + j0 * y;
        let e = (-y * dt).exp();
        Self {
            value: e * (j0 + j1 * dt) + goal,
            rate: e * (self.rate - j1 * y * dt),
        }
    }
}

pub(super) fn smooth(u: f32) -> f32 {
    let u = u.clamp(0.0, 1.0);
    u * u * (3.0 - 2.0 * u)
}
