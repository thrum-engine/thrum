use thrum_core::profile::Number;

use crate::{
    QueryError, Shape, SweepGap, Vector3,
    apart::apart,
    domain::validate_point,
    hull::{Hull, Vertex, box_axes},
    pair::pair,
    predicates::{conditioned, conditioned_parts, cross, determinant_sum, dot_sum},
};

mod capsule;
mod cuboid;
pub(super) mod hit;
mod hull;
mod sphere;
use hit::{RayHit, dominant_axis};
use sphere::{finite_sphere, sphere_overrun};

/// Cast from `start` to `start + motion` against a shape. A forward entry
/// within the contact tolerance along the ray beyond its end is reported at
/// fraction one, with the entry normal.
///
/// # Errors
/// Returns the input fault for an invalid shape, start or motion.
pub fn ray(start: Vector3, motion: Vector3, shape: Shape) -> Result<Option<RayHit>, QueryError> {
    shape.validate()?;
    validate_ray(start, motion)?;
    Ok(ray_validated(start, motion, shape))
}

pub(crate) fn validate_ray(start: Vector3, motion: Vector3) -> Result<(), QueryError> {
    validate_point(start)?;
    if !motion.is_finite() {
        return Err(QueryError::NonFinite);
    }
    let point = Shape::Sphere {
        center: start,
        radius: Number::ZERO,
    };
    point.validate_motion_end(motion)
}

pub(crate) fn ray_validated(start: Vector3, motion: Vector3, shape: Shape) -> Option<RayHit> {
    let point = Shape::Sphere {
        center: start,
        radius: Number::ZERO,
    };
    // A ray may touch within the tolerance past its end.
    if apart(point, motion, shape, SweepGap::Tolerance.units()) {
        debug_assert!(
            exact(start, motion, shape).is_none(),
            "{start:?} meets {shape:?}"
        );
        return None;
    }
    exact(start, motion, shape)
}

fn exact(start: Vector3, motion: Vector3, shape: Shape) -> Option<RayHit> {
    if let Shape::Hull { hull, center, axes } = shape {
        return hull::cast(start, motion, (hull, center, axes));
    }
    if let Shape::Cuboid { center, half_edges } = shape
        && half_edges
            .into_iter()
            .filter(|edge| *edge != Vector3::ZERO)
            .nth(1)
            .is_some()
    {
        return cuboid::cast(start, motion, center, half_edges);
    }
    let point = Shape::Sphere {
        center: start,
        radius: Number::ZERO,
    };
    if !matches!(shape, Shape::Triangle { .. }) {
        let contact = pair(point, shape);
        if contact.gap == Number::ZERO {
            return Some(RayHit {
                fraction: Number::ZERO,
                point: start,
                normal: contact.normal,
                depth: contact.depth,
            });
        }
    }
    let direction = motion.unit()?;
    let contact = match shape {
        Shape::Triangle { corners } => triangle(corners, start, motion),
        Shape::Sphere { center, radius } if radius == Number::ZERO => {
            point_hit(center, start, motion, direction)
        }
        Shape::Capsule {
            ends: [a, b],
            radius,
        } if a == b && radius == Number::ZERO => point_hit(a, start, motion, direction),
        Shape::Capsule {
            ends: [a, b],
            radius,
        } if radius == Number::ZERO => {
            let edge = Vertex::relative(b, a).parts();
            let normal = cross(conditioned(motion), conditioned(edge[0]))
                .cross(conditioned(edge[0]))
                .unit()
                .unwrap_or(-direction);
            segment_hit(
                [a, b].map(|end| {
                    let [head, tail] = Vertex::relative(end, start).parts();
                    [head, tail, Vector3::ZERO]
                }),
                edge,
                motion,
                direction,
                normal,
            )
        }
        Shape::Capsule {
            ends: [a, b],
            radius,
        } if a != b => capsule::cast([a, b], radius, start, motion, direction),
        Shape::Cuboid { center, half_edges } => {
            match half_edges.into_iter().find(|edge| *edge != Vector3::ZERO) {
                None => point_hit(center, start, motion, direction),
                Some(edge) => {
                    let [center, tail] = Vertex::relative(center, start).parts();
                    let normal = box_axes(half_edges)
                        .into_iter()
                        .skip(1)
                        .find_map(|axis| {
                            let speed = dot_sum(axis.direction, [motion]);
                            (speed != Number::ZERO).then(|| {
                                if speed > Number::ZERO {
                                    -axis.direction
                                } else {
                                    axis.direction
                                }
                            })
                        })
                        .unwrap_or(-direction);
                    segment_hit(
                        [[center, tail, -edge], [center, tail, edge]],
                        [edge, Vector3::ZERO],
                        motion,
                        direction,
                        normal,
                    )
                }
            }
        }
        _ => cast_round(shape, start, motion, direction),
    };
    contact.map(|(fraction, normal)| RayHit {
        fraction,
        point: start + motion * fraction,
        normal,
        depth: Number::ZERO,
    })
}

fn cast_round(
    shape: Shape,
    start: Vector3,
    motion: Vector3,
    direction: Vector3,
) -> Option<(Number, Vector3)> {
    let ((Hull::Point(center), Hull::Point(end_center))
    | (Hull::Segment([center, _]), Hull::Segment([end_center, _]))) = (
        Hull::new(shape, start),
        Hull::at_ray_end(shape, start, motion),
    )
    else {
        unreachable!("a sphere or a capsule with coincident ends");
    };
    let radius = shape.radius();
    finite_sphere(center, end_center, radius, motion, motion.length()).or_else(|| {
        sphere_overrun(end_center, radius, motion, direction).map(|normal| (Number::ONE, normal))
    })
}

fn point_hit(
    center: Vector3,
    start: Vector3,
    motion: Vector3,
    direction: Vector3,
) -> Option<(Number, Vector3)> {
    let line = conditioned(motion);
    let offset = Vertex::relative(center, start).parts();
    let scaled_offset = conditioned_parts(offset);
    if Vector3::AXES
        .into_iter()
        .any(|axis| determinant_sum(scaled_offset, [line, Vector3::ZERO], [axis]) != Number::ZERO)
    {
        return None;
    }
    // Once collinearity is known, use the dominant coordinate for the time
    // and for the signed overrun. Subtraction tails still matter at the end.
    let axis = dominant_axis(motion);
    let [head, tail] = offset;
    point_travel([head, tail, Vector3::ZERO], motion, direction, axis)
        .map(|fraction| (fraction, -direction))
}

fn point_travel(
    [head, tail, extent]: [Vector3; 3],
    motion: Vector3,
    direction: Vector3,
    axis: Vector3,
) -> Option<Number> {
    let projected = dot_sum(axis, [head, tail, extent]);
    if projected < Number::ZERO {
        return None;
    }
    let remaining = dot_sum(axis, [head, tail, extent, -motion]);
    if remaining > SweepGap::Tolerance.units() * direction.dot(axis) {
        return None;
    }
    Some(if remaining >= Number::ZERO {
        Number::ONE
    } else {
        (projected / motion.dot(axis)).min(Number::ONE)
    })
}

fn segment_hit(
    ends: [[Vector3; 3]; 2],
    edge: [Vector3; 2],
    motion: Vector3,
    direction: Vector3,
    normal: Vector3,
) -> Option<(Number, Vector3)> {
    let line = conditioned(motion);
    let edge = conditioned_parts(edge);
    let ray = [line, Vector3::ZERO];
    let (axis, rate) = Vector3::AXES
        .map(|axis| (axis, determinant_sum(ray, edge, [axis])))
        .into_iter()
        .max_by(|a, b| {
            a.1.abs()
                .partial_cmp(&b.1.abs())
                .expect("finite determinants")
        })?;
    let [a, b] = ends;
    if rate == Number::ZERO {
        // A parallel ray hits only if it shares the segment's line.
        if Vector3::AXES
            .into_iter()
            .any(|axis| determinant_sum(ray, [axis, Vector3::ZERO], a) != Number::ZERO)
        {
            return None;
        }
        let axis = dominant_axis(motion);
        return [a, b]
            .into_iter()
            .filter_map(|end| point_travel(end, motion, direction, axis))
            .min_by(|a, b| a.partial_cmp(b).expect("finite fractions"))
            .map(|fraction| (fraction, -direction));
    }
    // Intersect the two lines in their most transverse coordinate plane.
    // In that plane the segment endpoints must straddle the ray, and in
    // three dimensions the lines must be coplanar.
    let axis = [
        if rate > Number::ZERO { axis } else { -axis },
        Vector3::ZERO,
    ];
    if determinant_sum(ray, edge, a) != Number::ZERO
        || determinant_sum(ray, axis, a) < Number::ZERO
        || determinant_sum(ray, axis, b) > Number::ZERO
    {
        return None;
    }
    let travel = determinant_sum(edge, axis, a);
    if travel < Number::ZERO {
        return None;
    }
    let [head, tail, extent] = a;
    let remaining = determinant_sum(edge, axis, [head, tail, extent, -motion]);
    if remaining > rate.abs() / line.length() * SweepGap::Tolerance.units() {
        return None;
    }
    let fraction = if remaining >= Number::ZERO {
        Number::ONE
    } else {
        let motion_scale = motion.max_component() / line.max_component();
        (travel / (rate.abs() * motion_scale)).min(Number::ONE)
    };
    Some((fraction, normal))
}

fn triangle([a, b, c]: [Vector3; 3], start: Vector3, motion: Vector3) -> Option<(Number, Vector3)> {
    let [first, second] =
        [b, c].map(|corner| conditioned_parts(Vertex::relative(corner, a).parts()));
    let line = conditioned(motion);
    let speed = determinant_sum(first, second, [line]);
    if speed == Number::ZERO {
        return None;
    }
    let forward = speed > Number::ZERO;
    let [offset, tail] = Vertex::relative(a, start).parts();
    let toward_plane = determinant_sum(first, second, [offset, tail]);
    if toward_plane != Number::ZERO && (toward_plane > Number::ZERO) != forward {
        return None;
    }
    let remaining = determinant_sum(first, second, [offset, tail, -motion]);
    let beyond_end = remaining != Number::ZERO && (remaining > Number::ZERO) == forward;
    if beyond_end {
        let rate = speed.abs() / line.length();
        if remaining.abs() > rate * SweepGap::Tolerance.units() {
            return None;
        }
    }
    // The determinant of each edge and the ray gives the sign of the
    // opposite barycentric coordinate without rounding a point onto the plane.
    let [a, b, c] =
        [a, b, c].map(|corner| conditioned_parts(Vertex::relative(corner, start).parts()));
    for (from, to) in [(a, b), (b, c), (c, a)] {
        let side = determinant_sum(from, to, [line]);
        if side != Number::ZERO && (side > Number::ZERO) != forward {
            return None;
        }
    }
    let fraction = if toward_plane == Number::ZERO {
        Number::ZERO
    } else if remaining == Number::ZERO || beyond_end {
        Number::ONE
    } else {
        let motion_scale = motion.max_component() / line.max_component();
        (toward_plane / (speed * motion_scale)).min(Number::ONE)
    };
    let [x, y, z] = Vector3::AXES.map(|axis| determinant_sum(first, second, [axis]));
    let normal = Vector3::new(x, y, z).unit()?;
    Some((fraction, if forward { -normal } else { normal }))
}
