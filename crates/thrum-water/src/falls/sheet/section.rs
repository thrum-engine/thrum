//! Shared stations of the free sheet, before contact and release timing.
use crate::falls::segment::{COLUMNS, Segment};
use bytemuck::{Pod, Zeroable};
use glam::{DVec2, DVec3, Vec4};
use thrum_water_model::PathPoint;

pub(super) const ROWS: usize = 32;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(super) struct Vertex {
    pub(super) world_time: [f32; 4],
    pub(super) velocity_along: [f32; 4],
    pub(super) discharge: [f32; 4],
    pub(super) across_fraction: [f32; 4],
    pub(super) edge_receiver: [f32; 4],
}

fn point_at(segment: &Segment, fraction: f64) -> (DVec3, DVec3, f64, f64) {
    let distance = fraction * segment.bottom.distance;
    let path = &segment.data.path;
    let index = path
        .partition_point(|point| point.distance <= distance)
        .clamp(1, path.len() - 1);
    let a = path[index - 1];
    let stored = path[index];
    let b = if stored.distance > segment.bottom.distance && a.distance < segment.bottom.distance {
        segment.bottom
    } else {
        stored
    };
    let world = |p: PathPoint| DVec3::new(p.place[0], p.height, p.place[1]);
    let alpha = (distance - a.distance) / (b.distance - a.distance).max(1e-9);
    let position = world(a).lerp(world(b), alpha);
    let velocity = (world(b) - world(a)) / (b.time - a.time).max(1e-9);
    (
        position,
        velocity,
        (b.time - a.time).mul_add(alpha, a.time),
        distance,
    )
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "world metres become shader floats"
)]
pub(super) fn strip(
    segments: &[Segment],
    index: usize,
    sheet: thrum_water_model::SheetProfile,
    fraction: f64,
) -> [Vertex; 3] {
    let segment = &segments[index];
    let lip = segment.data.lip.map(DVec2::from_array);
    let centre = (lip[0] + lip[1]) * 0.5;
    let across = (lip[1] - lip[0]).normalize_or_zero();
    let level = segment
        .plunge
        .map_or(segment.bottom.height, |hit| hit.level);
    // A path entering at the bank is already below the pool's level,
    // so its foot stays on the rock as the surface moves.
    let contact = match segment.plunge {
        None => 0.0,
        Some(hit) if segment.bottom.height < hit.level - 0.01 => 1.0,
        Some(_) => 2.0,
    };
    let at = |side: usize| {
        let sample = |segment: &Segment| {
            if fraction >= 0.0 {
                return point_at(segment, fraction);
            }
            let lip = segment.data.path[0];
            let Some(tongue) = segment.tongue else {
                let (point, velocity, time, distance) = point_at(segment, 0.0);
                return (
                    point + DVec3::Y * segment.data.launch_depth,
                    velocity,
                    time,
                    distance,
                );
            };
            let world = |point: PathPoint| DVec3::new(point.place[0], point.height, point.place[1]);
            let z = world(lip) + DVec3::Y * segment.data.launch_depth;
            let a = world(tongue);
            (
                z.lerp(a, -fraction),
                (z - a) / -tongue.time,
                -fraction * tongue.time,
                -fraction * tongue.distance,
            )
        };
        let (mut world, mut velocity, mut time, mut distance) = sample(segment);
        let edge = side != 1;
        let outer = side / 2;
        let neighbour = if outer == 0 {
            index.checked_sub(1)
        } else {
            index.checked_add(1)
        };
        let joined = neighbour.and_then(|i| segments.get(i)).filter(|other| {
            edge && DVec2::from_array(other.data.lip[1 - outer]).distance_squared(lip[outer])
                < 1e-10
        });
        let mut discharge = segment.data.discharge;
        let mut launch = segment.data.launch_speed;
        let mut launch_depth = segment.data.launch_depth;
        let mut top = segment.data.path[0].height;
        let lip_place = if edge { lip[outer] } else { centre };
        if let Some(neighbour) = joined {
            let (p, v, t, d) = sample(neighbour);
            world = (world + p) * 0.5;
            velocity = (velocity + v) * 0.5;
            time = f64::midpoint(time, t);
            distance = f64::midpoint(distance, d);
            discharge = f64::midpoint(discharge, neighbour.data.discharge);
            launch = f64::midpoint(launch, neighbour.data.launch_speed);
            launch_depth = f64::midpoint(launch_depth, neighbour.data.launch_depth);
            top = f64::midpoint(top, neighbour.data.path[0].height);
        } else {
            let offset = lip_place - centre;
            world += DVec3::new(offset.x, 0.0, offset.y);
        }
        let physical = sheet.sample(discharge, launch, top - world.y, distance.max(0.0));
        if fraction >= 0.0 {
            let join = (1.0 - distance / (0.25 + 3.0 * launch_depth)).clamp(0.0, 1.0);
            world.y += launch_depth * join * join;
            let normal = DVec3::new(across.x, 0.0, across.y)
                .cross(velocity)
                .normalize_or_zero();
            let forward = DVec3::new(velocity.x, 0.12, velocity.z);
            let outward = if normal.dot(forward) >= 0.0 {
                normal
            } else {
                -normal
            };
            if !edge {
                let bulb = (4.0 * fraction * (1.0 - fraction)).max(0.0);
                world += outward * bulb * 0.65 * physical.thickness;
            }
        }
        Vertex {
            world_time: world.as_vec3().extend(time as f32).to_array(),
            velocity_along: velocity
                .as_vec3()
                .extend(lip_place.dot(across) as f32)
                .to_array(),
            discharge: [
                launch as f32,
                physical.white as f32,
                0.0, // distance since detaching from a support
                physical.thickness as f32,
            ],
            across_fraction: [
                across.x as f32,
                segment.bottom.distance as f32,
                across.y as f32,
                fraction as f32,
            ],
            edge_receiver: [
                f32::from(edge),
                level as f32,
                contact,
                f32::from(joined.is_some()),
            ],
        }
    };
    [at(0), at(1), at(2)]
}

pub(super) fn section_vertex(section: [Vertex; 3], distance: f32) -> Vertex {
    if distance >= 1.0 {
        return section[2];
    }
    let (a, b, t) = if distance <= 0.5 {
        (section[0], section[1], 2.0 * distance)
    } else {
        (section[1], section[2], 2.0 * distance - 1.0)
    };
    let interpolate = |a, b| Vec4::from_array(a).lerp(Vec4::from_array(b), t).to_array();
    Vertex {
        world_time: interpolate(a.world_time, b.world_time),
        velocity_along: interpolate(a.velocity_along, b.velocity_along),
        discharge: interpolate(a.discharge, b.discharge),
        across_fraction: interpolate(a.across_fraction, b.across_fraction),
        edge_receiver: interpolate(a.edge_receiver, b.edge_receiver),
    }
}

// Adjacent faces of the same lip share the exact same edge. Feather
// only at a bank. A column boundary is never a gap in the current.
#[expect(clippy::cast_precision_loss, reason = "fixed column count")]
pub(super) fn curtain(section: [Vertex; 3]) -> [Vertex; COLUMNS + 1] {
    std::array::from_fn(|column| {
        let part = column as f32 / COLUMNS as f32;
        let mut vertex = section_vertex(section, part);
        let edge = |end: Vertex, distance: f32| {
            (1.0 - end.edge_receiver[3]) * (1.0 - 6.0 * distance).max(0.0)
        };
        vertex.edge_receiver[0] = edge(section[0], part) + edge(section[2], 1.0 - part);
        vertex.edge_receiver[3] = 0.0;
        vertex
    })
}
