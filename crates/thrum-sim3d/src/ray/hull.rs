use super::hit::RayHit;
use crate::{ConvexHull, SweepGap, Vector3, convex::solid::Solid};
use thrum_core::profile::Number;

/// Where a ray first meets a hull, in the way of [`crate::ray()`].
pub(super) fn cast(
    start: Vector3,
    motion: Vector3,
    (hull, center, axes): (&'static ConvexHull, Vector3, [Vector3; 3]),
) -> Option<RayHit> {
    let solid = Solid::hull(hull, center - start, axes);
    // An entry within the contact tolerance past the ray's end counts as one at its end.
    let length = motion.length();
    let end = if length > Number::ZERO {
        Number::ONE + SweepGap::Tolerance.units() / length
    } else {
        Number::ONE
    };
    let (mut enter, mut leave) = (Number::ZERO, end);
    let mut struck = None;
    let mut depth: Option<(Number, Vector3)> = None;
    for face in solid.faces() {
        let Some(normal) = solid.normal(face) else {
            continue;
        };
        let height = -solid.corner(face[0]).dot(normal);
        let speed = motion.dot(normal);
        if depth.is_none_or(|(least, _)| -height < least) {
            depth = Some((-height, normal));
        }
        if height > Number::ZERO && speed >= Number::ZERO {
            return None;
        }
        if speed == Number::ZERO {
            continue;
        }
        let at = -height / speed;
        if speed < Number::ZERO {
            if height > Number::ZERO && at >= enter {
                enter = at;
                struck = Some(normal);
            }
        } else {
            leave = leave.min(at);
        }
        if enter > leave {
            return None;
        }
    }
    let Some(normal) = struck else {
        // It starts within the hull.
        let (depth, normal) = depth?;
        return Some(RayHit {
            fraction: Number::ZERO,
            point: start,
            normal,
            depth,
        });
    };
    let enter = enter.min(Number::ONE);
    Some(RayHit {
        fraction: enter,
        point: start + motion * enter,
        normal,
        depth: Number::ZERO,
    })
}
