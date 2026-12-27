//! A pair of rubber wellingtons for the ground-level footfall inspection.
//! The origin is at the centre of the heel on the underside of the sole.
//! Centimetre sections run from the back to the front of the shoe.

use super::{Vertex, cap, strip};
use glam::Vec3;

pub(super) fn build(vertices: &mut Vec<Vertex>) {
    const RUBBER: [f32; 3] = [0.028, 0.036, 0.046];
    const SOLE: [f32; 3] = [0.013, 0.018, 0.022];
    const BINDING: [f32; 3] = [0.38, 0.125, 0.009];
    const OCHRE: [f32; 3] = [0.76, 0.36, 0.032];
    const PANTS: [f32; 3] = [0.033, 0.069, 0.10];

    let section = |height: f32, back: f32, front: f32, half_width: f32| -> [Vec3; 32] {
        let middle = f32::midpoint(front, back);
        let length = (front - back) * 0.5;
        std::array::from_fn(|i| {
            let angle =
                std::f32::consts::TAU * f32::from(u8::try_from(i).expect("32 sections")) / 32.0;
            let (s, c) = angle.sin_cos();
            let x = c * length + middle;
            let z = s * half_width * (1.0 + 0.1 * c);
            Vec3::new(x, height, z) * 0.01
        })
    };
    let mut last = section(0., -5., 20., 5.);
    let mut under = last;
    under.reverse();
    cap(vertices, under, SOLE);
    for (h, back, front, width, colour) in [
        (0.6, -5.7, 21., 5.6, SOLE),
        (1.9, -5.7, 21., 5.6, RUBBER),
        (2.1, -5.8, 21.1, 5.7, BINDING),
        (2.6, -5.7, 21., 5.6, OCHRE),
        (3.3, -5.3, 20.8, 5.5, RUBBER),
        (4.6, -5.1, 20.4, 5.4, RUBBER),
        (5.8, -4.9, 19.2, 5.2, OCHRE),
        (6.6, -4.9, 17.4, 5.1, OCHRE),
        (8.0, -4.8, 12.2, 5.0, OCHRE),
        (10., -4.8, 8.6, 4.9, OCHRE),
        (12., -5.2, 7.3, 4.9, OCHRE),
        (13., -5.4, 7.3, 5., BINDING),
        (13.5, -5.3, 7.2, 5., OCHRE),
        (16., -5.6, 6.9, 5.2, OCHRE),
        (26., -7.6, 6.9, 6.4, OCHRE),
        (31., -7.9, 7.2, 6.8, OCHRE),
        (31.8, -8.1, 7.4, 7., BINDING),
        (33., -8.1, 7.4, 7., RUBBER),
        (33., -7., 6.4, 6., SOLE),
        (34., -7.4, 6.7, 6.2, PANTS),
        (36., -7.8, 7.1, 6.8, PANTS),
        (38., -7.6, 7., 6.6, PANTS),
        (66., -7.8, 8.6, 7.1, PANTS),
    ] {
        let next = section(h, back, front, width);
        strip(vertices, last, next, colour);
        last = next;
    }
    cap(vertices, last, PANTS);
}
