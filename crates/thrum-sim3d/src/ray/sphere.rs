//! Sphere intersections shared by round targets and capsule ends.
use crate::{
    SweepGap, Vector3,
    predicates::{conditioned, cross, cylinder_gap, dot_sum, squared_gap, squared_gap_with_terms},
    vector::n,
};
use thrum_core::profile::Number;

pub(super) fn sphere_overrun(
    center: Vector3,
    radius: Number,
    motion: Vector3,
    direction: Vector3,
) -> Option<Vector3> {
    let tolerance = SweepGap::Tolerance.units();
    let line = conditioned(motion);
    let length = line.length();
    let projected = dot_sum(line, [center]) / length;
    if projected < Number::ZERO {
        return None;
    }
    // If closest approach is past the allowance, the ray is still
    // approaching at the cutoff. Expand the squared distance there using
    // the projection so rounding a unit displacement cannot move the cutoff.
    if projected > tolerance
        && squared_gap_with_terms(
            Vector3::ZERO,
            center,
            radius,
            [tolerance * tolerance, -(tolerance + tolerance) * projected],
        ) > Number::ZERO
    {
        return None;
    }
    let chord_squared = -cylinder_gap(center, line, radius);
    if chord_squared < Number::ZERO {
        return None;
    }
    let half_chord = chord_squared.sqrt() / length;
    let perpendicular = cross(line, center) / length;
    (-direction * half_chord + direction.cross(perpendicular)).unit()
}

pub(super) fn finite_sphere(
    center: Vector3,
    end_center: Vector3,
    radius: Number,
    direction: Vector3,
    length: Number,
) -> Option<(Number, Vector3)> {
    // Ahead of the closest approach the endpoint must already be inside the
    // sphere. Compare in the endpoint's local frame before rounding a time.
    let toward = dot_sum(conditioned(direction), [end_center]);
    if toward >= Number::ZERO {
        let side = squared_gap(Vector3::ZERO, end_center, radius);
        if side > Number::ZERO {
            return None;
        }
        if side == Number::ZERO {
            let normal = (-end_center).unit().or_else(|| (-direction).unit())?;
            return Some((Number::ONE, normal));
        }
    }
    let (time, normal) = sphere(center, radius, direction)?;
    Some(((time / length).min(Number::ONE), normal))
}

fn sphere(center: Vector3, radius: Number, motion: Vector3) -> Option<(Number, Vector3)> {
    let direction = motion.unit()?;
    let projected = center.dot(direction);
    // Keep the supplied direction for the parallel test. Rounding it to a
    // unit vector first can make a ray miss an exactly collinear point.
    let motion = conditioned(motion);
    let length = motion.length();
    let perpendicular = cross(motion, center) / length;
    let across = perpendicular.length();
    if projected < Number::ZERO {
        return None;
    }
    // Near tangency a rounded perpendicular length can erase a crossing
    // or move its entry by much more than the length's own roundoff.
    let difference = radius - across;
    let offset = if difference.abs() < radius / n(1024) {
        let chord_squared = -cylinder_gap(center, motion, radius);
        if chord_squared < Number::ZERO {
            return None;
        }
        chord_squared.sqrt() / length
    } else {
        if difference < Number::ZERO {
            return None;
        }
        (difference * (radius + across)).sqrt()
    };
    let time = projected - offset;
    positive_hit(
        time,
        (-direction * offset + direction.cross(perpendicular))
            .unit()
            .unwrap_or(-direction),
    )
}

fn positive_hit(time: Number, normal: Vector3) -> Option<(Number, Vector3)> {
    (time >= Number::ZERO).then_some((time, normal))
}
