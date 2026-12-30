//! Detached near-spherical liquid parcels. The same normal and optical
//! diameter are used on both meshes, down to the eight-face spray proxy.
use super::vertex::Vertex;
use glam::Vec3;
use std::f32::consts::{PI, TAU};

/// An isolated parcel in air. The caller integrates the motion and
/// transfers its volume to the receiver on contact.
#[derive(Clone, Copy, Debug)]
pub struct Droplet {
    /// World centre in metres.
    pub centre: [f32; 3],
    /// Present world velocity in m/s.
    pub velocity: [f32; 3],
    /// Spherical radius in metres.
    pub radius: f32,
    /// Fraction of entrained air.
    pub aeration: f32,
}

impl Droplet {
    /// Append 224 triangles for a drop large enough to resolve.
    pub fn append(self, out: &mut Vec<Vertex>, elapsed: f32) {
        self.draw::<16, 8>(out, elapsed);
    }

    /// Append eight triangles for a distant or unresolved spray bead.
    pub fn spray(self, out: &mut Vec<Vertex>, elapsed: f32) {
        self.draw::<4, 2>(out, elapsed);
    }

    #[expect(
        clippy::cast_possible_truncation,
        reason = "metre offsets in display space"
    )]
    fn draw<const SIDES: usize, const ROWS: usize>(self, out: &mut Vec<Vertex>, elapsed: f32) {
        let v = Vec3::from_array(self.velocity);
        let motion = (v + 0.5 * elapsed * thrum_water_model::GRAVITY as f32 * Vec3::Y) * elapsed;
        let at = |n: Vec3| {
            let p = Vec3::from_array(self.centre) + n * self.radius;
            Vertex {
                position: p.to_array(),
                normal: n.to_array(),
                thickness: 2. * self.radius,
                aeration: self.aeration,
                curved: -1.,
                displacement: motion.to_array(),
                material: [p.x, p.z],
                turbulence: [0.; 2],
            }
        };
        let row = |i: usize| -> [Vertex; SIDES] {
            let (r, y) = (PI * i as f32 / ROWS as f32).sin_cos();
            std::array::from_fn(|j| {
                let (s, c) = (TAU * j as f32 / SIDES as f32).sin_cos();
                at(Vec3::new(r * c, y, r * s))
            })
        };
        let tip = at(Vec3::Y);
        let tail = at(Vec3::NEG_Y);
        let mut a = row(1);
        for j in 0..SIDES {
            out.extend([tip, a[(j + 1) % SIDES], a[j]]);
        }
        for i in 2..ROWS {
            let b = row(i);
            for j in 0..SIDES {
                let k = (j + 1) % SIDES;
                out.extend([a[j], a[k], b[j], a[k], b[k], b[j]]);
            }
            a = b;
        }
        for j in 0..SIDES {
            out.extend([tail, a[j], a[(j + 1) % SIDES]]);
        }
    }
}
