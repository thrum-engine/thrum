//! Common interpolation and repeatable sampling of integer sites.
pub(crate) fn smooth(x: f64) -> f64 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

pub(crate) fn unit(x: f64) -> bool {
    x.is_finite() && (0.0..=1.0).contains(&x)
}

pub(crate) fn lattice_random(seed: u32, i: u32, j: u32, g: u32, stream: u32) -> f64 {
    let mut x = i
        .wrapping_mul(0x9e37_79b1)
        .wrapping_add(j.wrapping_mul(0x85eb_ca77))
        .wrapping_add(g.wrapping_mul(0xc2b2_ae3d))
        .wrapping_add(
            stream
                .wrapping_add(131_u32.wrapping_mul(seed))
                .wrapping_mul(0x27d4_eb2f),
        );
    x ^= x >> 15;
    x = x.wrapping_mul(0x2c1b_3c6d);
    x ^= x >> 12;
    x = x.wrapping_mul(0x297a_2d39);
    x ^= x >> 15;
    f64::from(x) / 4_294_967_296.0
}
