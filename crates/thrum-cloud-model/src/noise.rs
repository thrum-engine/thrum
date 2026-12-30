//! Mip-zero reference for the GPU's two repeat-sampled, unorm8 volumes.
mod sample;
mod texels;
pub use texels::SHAPE_SIZE;
pub(crate) use texels::ShapeTexels;
/// Period in metres of the shape volume.
pub const SHAPE_PERIOD: f64 = 6400.0;
/// Horizontal period in metres of the broad bank-shaping octave.
pub const BANK_NOISE_PERIOD: f64 = 22_400.0;
/// Period in metres of the detail volume.
pub const DETAIL_PERIOD: f64 = 800.0;
/// Detail volume extent on each axis.
pub const DETAIL_SIZE: u32 = 64;

#[cfg(test)]
mod tests;

#[expect(
    clippy::cast_possible_truncation,
    reason = "wrapped texel coordinates are below the u32 texture size"
)]
fn volume<const N: usize>(
    point: [f64; 3],
    period: f64,
    size: u32,
    texel: impl Fn([u32; 3], [f64; 3]) -> [f64; N],
) -> [f64; N] {
    let size_f = f64::from(size);
    let (site, local) = lattice(point.map(|x| (x.rem_euclid(period) / period) * size_f - 0.5));
    interpolate(local, |offset| {
        let wrapped =
            std::array::from_fn(|i| (site[i] + offset[i]).rem_euclid(i64::from(size)) as u32);
        let uv = wrapped.map(|x| (f64::from(x) + 0.5) / size_f);
        texel(wrapped, uv)
    })
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "coordinates are bounded lattice positions"
)]
fn lattice(position: [f64; 3]) -> ([i64; 3], [f64; 3]) {
    (
        position.map(|x| x.floor() as i64),
        position.map(|x| x - x.floor()),
    )
}

fn interpolate<const N: usize>(f: [f64; 3], texel: impl Fn([i64; 3]) -> [f64; N]) -> [f64; N] {
    let mut value = [0.0; N];
    for z in 0..=1 {
        for y in 0..=1 {
            for x in 0..=1 {
                let offset = [x, y, z];
                let weight = (0..3)
                    .map(|i| if offset[i] == 0 { 1.0 - f[i] } else { f[i] })
                    .product::<f64>();
                for (sum, sample) in value.iter_mut().zip(texel(offset)) {
                    *sum += weight * sample;
                }
            }
        }
    }
    value
}
