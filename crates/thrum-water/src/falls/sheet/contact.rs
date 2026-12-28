use super::super::{
    rocks::Rocks,
    runoff::{Knot, Runoff},
};
use super::{COLUMNS, ROWS, Segment, Vertex, curtain, strip};
use glam::Vec3;
use thrum_water_model::{Plunge, SheetProfile};

pub(in crate::falls) type Bends = [Option<Runoff>; COLUMNS + 1];

impl Vertex {
    pub(super) fn knot(self, fraction: f32) -> Knot {
        Knot {
            place: Vec3::from_slice(&self.world_time),
            velocity: Vec3::from_slice(&self.velocity_along),
            time: self.world_time[3],
            distance: self.across_fraction[1] * fraction,
        }
    }

    // A passing fold reaches either side of the still trajectory. Resolve
    // both clearances when the geometry changes, including near misses
    // that did not turn the stream. Leave room for the film and the chord
    // between adjacent stations. Negative air distance carries attenuation
    // only until the vertex shader. Detached paths never need this slot.
    pub(super) fn shelter(&mut self, rocks: &Rocks) {
        if self.edge_receiver[3] >= 1.0 {
            return;
        }
        let [x, _, z, _] = self.across_fraction;
        let place = Vec3::from_slice(&self.world_time);
        let reserve = 0.045 + 0.5 * self.discharge[3];
        let reach = 0.22 + reserve;
        let axis = Vec3::new(-z, 0.0, x) * reach;
        for to in [place - axis, place + axis] {
            if let Some(hit) = rocks.sweep(place, to) {
                let allowed = (hit.fraction * reach - reserve).max(0.0) / 0.22;
                self.discharge[2] = self.discharge[2].min(allowed - 1.0);
            }
        }
    }

    fn deflect(&mut self, path: &Runoff) {
        let f = self.across_fraction[3];
        // Unresolved folding would push the skin through the support.
        // Settle onto the rock before the contact and preserve that
        // attachment downstream of the strike.
        self.edge_receiver[3] =
            1.0 - ((path.first - f) * self.across_fraction[1] / 0.32).clamp(0.0, 1.0);
        let Some((p, normal, air)) = path.sample(f) else {
            return;
        };
        let speed = p.velocity.length().max(0.1);
        let flux = self.discharge[3] * Vec3::from_slice(&self.velocity_along).length();
        let thickness = (flux / speed).min(0.21);
        let leave = (p.time - path.spray.time).max(0.0);
        let lift = (0.009 + 0.53 * thickness) * (-air * 4.0).exp();
        let place = p.place + normal * lift;
        self.discharge[2] = air;
        self.world_time = place.extend(p.time).to_array();
        self.velocity_along[..3].copy_from_slice(&p.velocity.to_array());
        self.discharge[3] = thickness;
        self.discharge[1] = self.discharge[1].max(0.82 * (-leave * 2.7).exp());
    }
}

#[expect(clippy::cast_precision_loss, reason = "bounded row count")]
pub(in crate::falls) fn route(segments: &mut [Segment], rocks: &Rocks, profile: SheetProfile) {
    for index in 0..segments.len() {
        // Use the same physical chords at every presentation density.
        let section = |t| curtain(strip(segments, index, profile, t));
        let mut columns = std::array::from_fn::<_, { COLUMNS + 1 }, _>(|_| None);
        let mut a = section(0.0);
        let mut any = false;
        for row in 1..=ROWS {
            let t = row as f32 / ROWS as f32;
            let b = section(f64::from(t));
            for (i, path) in columns.iter_mut().enumerate() {
                if path.is_some() {
                    continue;
                }
                let from = a[i].knot(t - 1.0 / ROWS as f32);
                let to = b[i].knot(t);
                let Some(hit) = rocks.sweep(from.place, to.place) else {
                    continue;
                };
                let level = b[i].edge_receiver[1];
                if from.place.lerp(to.place, hit.fraction).y <= level + 0.004 {
                    continue;
                }
                let forward = (from.velocity * Vec3::new(1.0, 0.0, 1.0)).normalize_or_zero();
                *path = Some(Runoff::turn(
                    rocks,
                    from,
                    to,
                    hit,
                    b[i].across_fraction[1],
                    level,
                    forward,
                ));
                any = true;
            }
            a = b;
        }
        if any {
            segments[index].bends = Some(Box::new(columns));
        }
    }
}

// A stream tube cannot stretch a sheet across two different sides
// of a boulder. Continue each half independently where the cross
// section opens, with a soft edge and its own time in flight.
pub(super) fn split(a: Vertex, b: Vertex) -> Option<[Vertex; 2]> {
    if a.edge_receiver[3] + b.edge_receiver[3] == 0.0 {
        return None;
    }
    let place = |v: Vertex| Vec3::from_slice(&v.world_time);
    let delta = place(b) - place(a);
    let step = (b.velocity_along[3] - a.velocity_along[3]).abs().max(0.001);
    let across = Vec3::new(a.across_fraction[0], 0.0, a.across_fraction[2]);
    let shear = (delta - step * across).length() / step;
    let stretch = delta.length() / step;
    let strain = (stretch - 1.15).max(shear - 0.62);
    if strain <= 0.0 {
        return None;
    }
    let separate = (strain * 1.57).min(1.0);
    let middle = super::section_vertex([a, a, b], 0.75);
    let bank = |mut v: Vertex, sign: f32| {
        let velocity = Vec3::from_slice(&v.velocity_along).normalize_or_zero();
        let lateral = (across - velocity * across.dot(velocity)).normalize_or(across);
        let limit = 0.48 * step;
        let width = limit * (0.63 + 0.37 * (v.discharge[3] / 0.04).min(1.0));
        let p = place(v) + sign * width * lateral;
        v.world_time[..3].copy_from_slice(&p.to_array());
        v.velocity_along[3] += sign * 0.5 * step;
        v.edge_receiver[0] = 1.0;
        super::section_vertex([middle, middle, v], 0.5 + 0.5 * separate)
    };
    Some([bank(a, 1.0), bank(b, -1.0)])
}

impl Segment {
    pub(super) fn turn(&self, mut row: [Vertex; COLUMNS + 1]) -> [Vertex; COLUMNS + 1] {
        if let Some(paths) = self.bends.as_deref() {
            for (vertex, path) in row.iter_mut().zip(paths) {
                if let Some(bend) = path {
                    vertex.deflect(bend);
                }
            }
        }
        row
    }

    // Integrate momentum and head over part of the measured lip. End
    // columns have half weight so adjacent pieces share a column exactly.
    // A trapped column delivers neither momentum nor work to the pool.
    #[expect(clippy::cast_precision_loss, reason = "bounded column count")]
    pub(in crate::falls) fn arrival(&self, piece: usize, pieces: usize) -> Option<Plunge> {
        let mut result = self.plunge?;
        let span = COLUMNS / pieces;
        let start = span * piece;
        let end = start + span;
        let [a, b] = self.data.lip.map(glam::DVec2::from_array);
        let straight =
            |part: f64| (glam::DVec2::from_array(result.place) + (b - a) * (part - 0.5)).to_array();
        let Some(paths) = self.bends.as_deref() else {
            result.place = straight((piece as f64 + 0.5) / pieces as f64);
            return Some(result);
        };
        let mut flow = 0.0;
        let mut centre = glam::DVec2::ZERO;
        let mut time = 0.0;
        let mut vertical = 0.0;
        let mut head = 0.0;
        for (i, path) in paths[start..=end].iter().enumerate() {
            let f = (start + i) as f64 / COLUMNS as f64;
            let weight = if i == 0 || i == span { 0.5 } else { 1.0 };
            let mut foot = result;
            if let Some(path) = path {
                let Some(hit) = path.arrival(foot) else {
                    continue;
                };
                foot = hit;
            } else {
                foot.place = straight(f);
            }
            centre += glam::DVec2::from_array(foot.place) * weight;
            time += foot.time * weight;
            vertical += foot.normal_speed * weight;
            head += foot.drop * weight;
            flow += weight;
        }
        if flow == 0.0 {
            return None;
        }
        result.place = (centre / flow).to_array();
        result.time = time / flow;
        result.normal_speed = vertical / span as f64;
        result.drop = head / span as f64;
        Some(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use bytemuck::Zeroable;

    #[test]
    fn one_rock_cannot_open_a_seam_in_the_water_beside_it() {
        use thrum_water_model::{Below, FallSegment, PathPoint};
        let lip = |id: u32| {
            let x = f64::from(id) - 1.0;
            let start = PathPoint {
                place: [x + 0.5, 0.0],
                height: 2.0,
                time: 0.0,
                distance: 0.0,
            };
            let bottom = PathPoint {
                place: [x + 0.5, 1.3],
                height: 0.0,
                time: 0.65,
                distance: 2.0_f64.hypot(1.3),
            };
            Segment {
                data: FallSegment {
                    id: u64::from(id),
                    lip: [[x, 0.0], [x + 1.0, 0.0]],
                    discharge: 0.06,
                    launch_depth: 0.03,
                    launch_speed: 2.0,
                    below: Below::Reach("pool".into()),
                    path: vec![start, bottom],
                },
                plunge: None,
                bottom,
                tongue: None,
                bends: None,
            }
        };
        let mut segments = [lip(0), lip(1)];
        let rock = Rocks::new([
            [[-1.2, 0.84, 0.0], [-1.2, 0.84, 1.0], [-0.36, 0.84, 1.0]],
            [[-0.36, 0.84, 1.0], [-0.36, 0.84, 0.0], [-1.2, 0.84, 0.0]],
        ])
        .unwrap();
        let profile = SheetProfile::default();
        route(&mut segments, &rock, profile);
        assert!(segments[0].bends.is_some() && segments[1].bends.is_none());
        for spacing in [0.1, 0.2, 0.45, 1.2] {
            let mut survey = super::super::transit::Survey::default();
            super::super::mesh(
                &mut survey,
                0,
                &segments,
                spacing,
                profile,
                Some(&rock),
                0.0,
            );
            let mut transit = super::super::transit::Transit::default();
            transit.record(0., true, Some(survey), usize::MAX);
            let vertices = transit.vertices;
            // Each station on the join must have a vertex on both
            // sides. The GPU moves it by the same departure time.
            let mut edges = [Vec::new(), Vec::new()];
            for triangle in vertices.as_chunks::<3>().0 {
                let right = triangle.iter().any(|v| v.world_time[0] > 0.0);
                for v in triangle.iter().filter(|v| v.world_time[0] == 0.0) {
                    edges[usize::from(right)].push((v.world_time, v.across_fraction[3]));
                }
            }
            for edge in &mut edges {
                edge.sort_by(|a, b| a.1.total_cmp(&b.1));
                edge.dedup();
            }
            assert!(edges[0].len() > 4);
            assert_eq!(edges[0], edges[1], "row spacing {spacing}");
        }
    }

    #[test]
    fn folds_respect_clearance_on_both_sides_of_the_trajectory() {
        let wall = |z| [[-1.0, -1.0, z], [1.0, -1.0, z], [0.0, 1.0, z]];
        let limits = |front: f32, back: f32| {
            let rocks = Rocks::new([wall(front), wall(-back)]).unwrap();
            let mut vertex = Vertex::zeroed();
            vertex.across_fraction[0] = 1.0;
            vertex.discharge[3] = 0.02;
            vertex.shelter(&rocks);
            0.22 * (1.0 + vertex.discharge[2])
        };
        assert!((limits(0.7, 0.8) - 0.22).abs() < 1e-5);
        assert!(limits(0.04, 0.22) < 1e-5);
        assert!((limits(0.17, 0.14) - 0.085).abs() < 1e-5);
        assert!((limits(0.14, 0.17) - 0.085).abs() < 1e-5);
    }
}
