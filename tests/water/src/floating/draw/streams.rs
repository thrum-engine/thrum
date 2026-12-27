//! The visible skin is built from accepted transfers. Each section of a jet
//! follows the velocity at release, retaining its tail after the port dries.
mod tap;
use crate::floating::dock::PORT_WIDTH;
use crate::floating::dock::{BARREL_RADIUS, BASE, Dock, FLOOR, HOLE_X, RAIL, SIDE, Snapshot};
use glam::{Vec3, vec3};
use std::f32::consts::TAU;
use thrum_water::liquid::{Droplet, FreeJet, JetImpact, JetRelease, Vertex};

const G: f32 = 9.81;

fn point(position: Vec3, normal: Vec3, thickness: f32, aeration: f32, curved: f32) -> Vertex {
    Vertex {
        position: position.to_array(),
        material: [position.x, position.z],
        turbulence: [0.; 2],
        normal: normal.to_array(),
        thickness,
        aeration,
        curved,
        displacement: [0.0; 3],
    }
}

fn strip<const N: usize>(out: &mut Vec<Vertex>, a: [Vertex; N], b: [Vertex; N]) {
    for i in 0..N {
        let j = (i + 1) % N;
        out.extend([a[i], a[j], b[i], a[j], b[j], b[i]]);
    }
}

fn moving(mut v: Vertex, delta: Vec3) -> Vertex {
    v.displacement = delta.to_array();
    v
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "local world coordinates and bounded display clock"
)]
fn jet(
    out: &mut Vec<Vertex>,
    dock: &Dock,
    s: Snapshot,
    index: usize,
    water: f32,
    dt: f32,
) -> Option<(JetImpact, f32)> {
    let across = if dock.boat {
        s.pose().as_mat4().transform_vector3(Vec3::X)
    } else {
        Vec3::X
    };
    let mut jet = FreeJet::new(dock.boat.then_some(PORT_WIDTH), across.to_array());
    jet.bore = if dock.boat { 0.098 } else { 0.028 };
    let mut releases = [JetRelease::default(); 65];
    let mut count = 0;
    let mut last_time = f64::INFINITY;
    for parcel in std::iter::once(&s).chain(dock.history.iter()) {
        if parcel.time > s.time || parcel.time >= last_time - 0.0001 {
            continue;
        }
        last_time = parcel.time;
        let age = (s.time - parcel.time) as f32;
        let (origin, velocity, area) = match index {
            i if dock.boat && parcel.speeds[i] > 0.0 && parcel.areas[i] > 1e-8 => (
                parcel.pose().as_mat4().transform_point3(vec3(
                    HOLE_X[i] as f32,
                    (FLOOR + parcel.port_level(i)) as f32,
                    -0.702,
                )),
                parcel
                    .pose()
                    .as_mat4()
                    .transform_vector3(Vec3::Z * parcel.speeds[i] as f32),
                parcel.areas[i],
            ),
            0 if !dock.boat && parcel.speeds[0] < 0.0 && parcel.areas[0] > 1e-8 => (
                vec3(
                    0.0,
                    (BASE + parcel.sill) as f32,
                    crate::floating::dock::contact::NOZZLE as f32,
                ),
                -Vec3::Z * parcel.speeds[0] as f32,
                parcel.areas[0],
            ),
            _ => {
                jet.append(out, &releases[..count], dt, None);
                count = 0;
                continue;
            }
        };
        let height = origin.y - water;
        if height < 0.0 {
            jet.append(out, &releases[..count], dt, None);
            return None;
        }
        let flight = if dock.boat {
            (velocity.y + (velocity.y * velocity.y + 2.0 * G * height).sqrt()) / G
        } else {
            parcel.landed.map_or(f32::INFINITY, |t| t as f32)
        };
        let elapsed = age.min(flight);
        let centre = origin + elapsed * (velocity - Vec3::Y * (0.5 * G * elapsed));
        // Contact can lie between accepted releases. Match the label to
        // the clipped age as well, so the last corrugation cannot jump a tick.
        let mut label = parcel.travel[index];
        if age > flight && count > 0 {
            let recent = releases[count - 1];
            let fraction = (f64::from(age - flight) / (f64::from(age) - recent.age)).clamp(0., 1.);
            label += (recent.label - label) * fraction;
        }
        releases[count] = JetRelease {
            origin: origin.to_array(),
            velocity: velocity.to_array(),
            area_m2: area,
            age: f64::from(elapsed),
            label,
        };
        count += 1;
        if age >= flight {
            let hit = jet.append(out, &releases[..count], dt, Some(centre.y));
            // A closing tail stops producing impacts once the last parcel lands.
            let live = (s.time - parcel.started[index]) as f32 - flight;
            return hit.filter(|_| age - flight <= 0.018).map(|p| (p, live));
        }
    }
    jet.append(out, &releases[..count], dt, None);
    None
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "dock geometry in local graphics precision"
)]
fn spill(out: &mut Vec<Vertex>, s: Snapshot, dt: f32) {
    const W: usize = 21;
    let pose = s.pose().as_mat4();
    for (i, [x, z, length]) in RAIL.into_iter().enumerate() {
        let x = x as f32;
        let z = z as f32;
        let inward = if i < 6 {
            -z.signum() * Vec3::Z
        } else {
            -x.signum() * Vec3::X
        };
        let axis = if i < 6 { Vec3::X } else { Vec3::Z };
        let origin = pose.transform_point3(vec3(x, SIDE as f32, z));
        let axis = pose.transform_vector3(axis);
        let inward = pose.transform_vector3(inward);
        let profile: [_; W] = std::array::from_fn(|j| {
            let u = j as f64 / (W - 1) as f64;
            let [h, speed, time] = s.spill_at(i, u).map(|a| a as f32);
            let d = ((u - 0.5) * length) as f32;
            (origin + axis * d, h, speed, time)
        });
        if profile.iter().all(|p| p.1 <= 0.0) {
            continue;
        }
        // Vary the reach along the rail. One panel's end is its
        // neighbour's start, even at the last wetted fraction.
        let row = |r: usize| -> [Vertex; W] {
            let f = (r.saturating_sub(1)) as f32 / 8.0;
            std::array::from_fn(|j| {
                let (p, head, speed, fall) = profile[j];
                let age = f * fall;
                let flow = inward * speed - Vec3::Y * (G * age);
                let n = (inward * (G * age) + Vec3::Y * speed).normalize_or(Vec3::Y);
                let breadth = head * speed / flow.length().max(0.001);
                let reach = if r == 0 { 0.0 } else { 0.115 + speed * age };
                let centre = p + inward * reach + Vec3::Y * (head - 0.5 * G * age * age);
                let travel = s.time as f32 - age;
                let d = p.dot(axis);
                // Keep the outside edge continuous with the rail. Limit
                // the corrugation to wavelengths the span can resolve.
                let (a, da) = (9.1 * d + travel * 5.2).sin_cos();
                let (b, db) = (16.3 * d - travel * 8.6 + a).sin_cos();
                let (c, dc) = (31.7 * d + travel * 15.3 + b).sin_cos();
                let ripple = a * 0.49 + b * 0.32 + c * 0.19;
                let slope = da * 4.459
                    + db * (16.3 + 9.1 * da) * 0.32
                    + dc * (31.7 + db * (16.3 + 9.1 * da)) * 0.19;
                let edge = smooth(0.0, 0.06, head);
                let amplitude = breadth.min(0.16) * 0.088 * f;
                let point_on_face =
                    centre + n * (amplitude * ripple) - Vec3::Y * (f.powi(5) * 0.026);
                let normal = (n - axis * (amplitude * slope)).normalize();
                let air = f.powi(4) * (0.31 + 0.27 * ripple) * edge;
                let mut v = moving(point(point_on_face, normal, breadth, air, 0.65), flow * dt);
                v.material = [d, travel * 1.65];
                v
            })
        };
        let mut a = row(0);
        for r in 1..=9 {
            let b = row(r);
            for j in 0..W - 1 {
                if profile[j].1.max(profile[j + 1].1) > 0.0005 {
                    out.extend([a[j], a[j + 1], b[j], b[j], a[j + 1], b[j + 1]]);
                }
            }
            a = b;
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "bounded local presentation geometry"
)]
pub(in crate::floating) fn liquid_mesh(out: &mut Vec<Vertex>, dock: &Dock, alpha: f32, dt: f32) {
    if let Some(cup) = &dock.cup {
        cup_surface(out, cup, f64::from(alpha), dt);
    }
    let s = dock.display(alpha);
    if dock.boat && s.submerged() {
        return;
    }
    let pose = s.pose().as_mat4();
    let y = (s.depth + if dock.boat { FLOOR } else { 0.0 }) as f32;
    let mut impacts = [None; 3];
    if dock.boat {
        spill(out, s, dt);
        for (i, hit) in impacts.iter_mut().enumerate() {
            if !s.open(i) {
                continue;
            }
            let point = [HOLE_X[i], -0.60];
            let column = dock
                .slosh
                .as_ref()
                .and_then(|v| v.elevation_m(point))
                .unwrap_or(0.0);
            let surface =
                pose.transform_point3(vec3(point[0] as f32, y + column as f32, point[1] as f32));
            *hit = jet(out, dock, s, i, surface.y, dt);
        }
    } else {
        impacts[0] = tap::fall(out, dock.barrel.as_ref().expect("round tank"), s, dt);
        // The receiving sea owns the burst. Its contact bank uses
        // the mass that lands, even after the inlet closes.
        jet(out, dock, s, 0, s.sea as f32, dt);
    }
    let local = pose.inverse();
    for (hit, age) in impacts.into_iter().flatten() {
        hit.splash(out, s.depth as f32, age, dt, |drop| {
            let p = local.transform_point3(Vec3::from_array(drop.centre));
            if dock.boat {
                p.x.abs() < 1.5 && p.z.abs() < 0.70
            } else {
                p.x.hypot(p.z) < BARREL_RADIUS as f32
            }
        });
    }
    if s.depth < 0.0005 {
        return;
    }
    let prior = dock
        .history
        .iter()
        .find(|p| p.time <= s.time - f64::from(dt));
    let last = if dt > 0.0 {
        prior.copied().unwrap_or(s)
    } else {
        s
    };
    let from = last.pose().as_mat4();
    let dy = (last.depth - s.depth) as f32;
    let skin = |x: f32, z: f32, field: [f64; 3], air: f32| {
        let local = vec3(x, y, z);
        let p = pose.transform_point3(local);
        let h = field[1] as f32;
        let slope = vec3(field[0] as f32, 0.0, field[2] as f32);
        let mut v = moving(
            point(
                p + pose.y_axis.truncate() * h,
                pose.transform_vector3((Vec3::Y - slope).normalize()),
                (s.depth as f32 + h).max(0.),
                air,
                0.0,
            ),
            p - from.transform_point3(local + Vec3::Y * dy),
        );
        v.material = [x, z];
        v
    };
    if let Some(ref waves) = dock.slosh {
        let field = waves.field::<49, 25>(f64::from(alpha));
        let row = |i: usize| -> [Vertex; 25] {
            let x = i as f32 / 48.0 * 3.0 - 1.5;
            std::array::from_fn(|j| {
                skin(
                    x,
                    j as f32 / 24.0 * 1.4 - 0.7,
                    field[i][j],
                    dock.froth.as_ref().map_or(0.0, |f| f.coverage(i, j, alpha)),
                )
            })
        };
        let mut a = row(0);
        for i in 1..=48 {
            let b = row(i);
            for j in 0..24 {
                out.extend([a[j], a[j + 1], b[j], b[j], a[j + 1], b[j + 1]]);
            }
            a = b;
        }
    } else {
        // Below the free surface the cut exposes liquid as well as wood.
        // Keep the side just inside the polygonal stave on both sides
        // of a seam. The cut geometry clips this patch in every view.
        if s.open(0) {
            let r = BARREL_RADIUS as f32 - 0.004;
            let lo = (s.sill as f32 - 0.064).max(0.);
            let hi = (s.sill as f32 + 0.064).min(y);
            if hi > lo {
                let edge = |i: usize, h: f32| {
                    let x = 0.07 * (i as f32 / 4.0 - 1.0);
                    let z = (r * r - x * x).sqrt();
                    let p = pose.transform_point3(vec3(x, h, z));
                    let mut v = point(p, vec3(x / r, 0., z / r), 2. * z, 0., 0.);
                    v.material = [x, h];
                    v
                };
                for i in 0..8 {
                    let a = edge(i, lo);
                    let b = edge(i + 1, lo);
                    let c = edge(i, hi);
                    let d = edge(i + 1, hi);
                    out.extend([a, b, c, c, b, d]);
                }
            }
        }
        let barrel = dock.barrel.as_ref().expect("round tank");
        let field = barrel.waves.field(f64::from(alpha));
        let ring = |i: usize| -> [Vertex; 56] {
            let radius = BARREL_RADIUS as f32 * i as f32 / 12.0;
            std::array::from_fn(|j| {
                let (sine, cosine) = (TAU * j as f32 / 56.0).sin_cos();
                skin(
                    radius * cosine,
                    radius * sine,
                    field[i][j],
                    barrel.film.coverage(i, j, alpha),
                )
            })
        };
        let mut a = ring(1);
        for j in 0..56 {
            out.extend([
                skin(0.0, 0.0, field[0][0], barrel.film.coverage(0, 0, alpha)),
                a[j],
                a[(j + 1) % 56],
            ]);
        }
        for i in 2..=12 {
            let b = ring(i);
            strip(out, a, b);
            a = b;
        }
    }
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "small cup in rendering precision"
)]
fn cup_surface(out: &mut Vec<Vertex>, cup: &crate::floating::dock::cup::Cup, alpha: f64, dt: f32) {
    use crate::floating::dock::cup::{BASE, RADIUS};
    let field = cup.waves.field(alpha);
    let depth = cup.depth(alpha);
    let ring = |i: usize| -> [Vertex; 40] {
        std::array::from_fn(|j| {
            let (s, c) = (TAU * j as f32 / 40.).sin_cos();
            let r = RADIUS as f32 * i as f32 / 9.;
            let [dx, dy, dz] = field[i][j];
            let h = (depth + dy) as f32;
            point(
                BASE + vec3(r * c, h, r * s),
                vec3(-dx as f32, 1., -dz as f32).normalize(),
                h,
                0.,
                0.,
            )
        })
    };
    let mut last = ring(0);
    for i in 1..field.len() {
        let next = ring(i);
        strip(out, last, next);
        last = next;
    }
    if let Some((centre, velocity, radius)) = cup.droplet() {
        Droplet {
            centre: centre.to_array(),
            velocity: velocity.to_array(),
            radius,
            aeration: 0.,
        }
        .append(out, dt);
    }
}

fn smooth(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
