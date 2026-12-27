//! Sample sections in release coordinates. The axial sample distance
//! resolves the inlet modes independently of the fixed simulation rate.
use super::{FreeJet, JetImpact, JetRelease, Snapshot, Vec3, Vertex};
use crate::floating::dock::{BASE, TAP, TAP_RADIUS, TAP_SPEED, barrel::Barrel};
use thrum_water_model::GRAVITY;

#[expect(clippy::cast_possible_truncation, reason = "local nozzle radius")]
pub(super) fn fall(
    out: &mut Vec<Vertex>,
    barrel: &Barrel,
    s: Snapshot,
    dt: f32,
) -> Option<(JetImpact, f32)> {
    let head = TAP[1] - BASE - s.depth;
    let speed = (TAP_SPEED * TAP_SPEED + 2. * GRAVITY * head).sqrt();
    let flight = 2. * head / (speed + TAP_SPEED);
    let touch = s.time - flight;
    let tap = &barrel.tap;
    let mut impact = None;
    let mut jet = FreeJet::new(None, Vec3::X.to_array());
    jet.wander = true;
    for [start, end] in barrel.releases().rev() {
        let last = start.max(touch);
        let first = end.min(s.time);
        if first <= last {
            continue;
        }
        let release = |birth| JetRelease {
            origin: TAP.map(|a| a as f32),
            velocity: (Vec3::NEG_Y * TAP_SPEED as f32).to_array(),
            area_m2: std::f64::consts::PI * TAP_RADIUS * TAP_RADIUS,
            label: tap.label(birth),
            age: s.time - birth,
        };
        let contact = jet.append(
            out,
            &[release(first), release(last)],
            dt,
            (touch >= start).then_some((BASE + s.depth) as f32),
        );
        impact = impact.or_else(|| contact.map(|p| (p, (touch - start) as f32)));
    }
    impact
}
