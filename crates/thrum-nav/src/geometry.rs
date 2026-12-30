//! Distances, orientation and projection across the ground.

use thrum_core::profile::Number;
use thrum_sim3d::Vector3;

pub(super) fn n(value: i32) -> Number {
    Number::from_i32(value)
}

/// Twice the signed area of (a, b, c) on the ground: positive when c lies to
/// the left of a to b.
pub(crate) fn cross2(a: Vector3, b: Vector3, c: Vector3) -> Number {
    (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x)
}

pub(crate) fn flat_distance_squared(a: Vector3, b: Vector3) -> Number {
    let (dx, dz) = (a.x - b.x, a.z - b.z);
    dx * dx + dz * dz
}

/// Closest point to `p` on the ground projection of a segment, lifted onto it.
pub(crate) fn closest_on_segment(a: Vector3, b: Vector3, p: Vector3) -> (Number, Vector3) {
    let (dx, dz) = (b.x - a.x, b.z - a.z);
    let length = dx * dx + dz * dz;
    let t = if length > Number::ZERO {
        ((p.x - a.x) * dx + (p.z - a.z) * dz) / length
    } else {
        Number::ZERO
    };
    let t = t.clamp(Number::ZERO, Number::ONE);
    (t, a + (b - a) * t)
}

/// Closest point on a convex polygon to `p` across the ground, at the
/// polygon's height there.
pub(crate) fn closest_on_polygon(points: &[Vector3], p: Vector3) -> Vector3 {
    if points.is_empty() {
        return p;
    }
    let count = points.len();
    let mut positive = true;
    let mut negative = true;
    for e in 0..count {
        let side = cross2(points[e], points[(e + 1) % count], p);
        positive &= side >= Number::ZERO;
        negative &= side <= Number::ZERO;
    }
    if positive || negative {
        for i in 1..count - 1 {
            let (a, b, c) = (points[0], points[i], points[i + 1]);
            let area = cross2(a, b, c);
            if area == Number::ZERO {
                continue;
            }
            let u = cross2(b, c, p) / area;
            let v = cross2(c, a, p) / area;
            let w = Number::ONE - u - v;
            let eps = n(-1) / n(1 << 12);
            if u >= eps && v >= eps && w >= eps {
                let y = a.y * u + b.y * v + c.y * w;
                return Vector3::new(p.x, y, p.z);
            }
        }
    }
    let mut best = (Number::ZERO, points[0]);
    for e in 0..count {
        let (_, point) = closest_on_segment(points[e], points[(e + 1) % count], p);
        let distance = flat_distance_squared(point, p);
        if e == 0 || distance < best.0 {
            best = (distance, point);
        }
    }
    best.1
}
