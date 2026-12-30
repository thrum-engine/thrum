//! Deterministic images and cloud volumes for the example assets.

use crate::texture::encode_volume;
use std::path::Path;

/// Write a `size`×`size` sRGB checker PNG alternating `colour` with white.
///
/// # Errors
/// I/O or encoding failure.
pub fn write_checker_png(path: &Path, size: u32, colour: [u8; 3]) -> std::io::Result<()> {
    let image = image::RgbaImage::from_fn(size, size, |x, y| {
        if ((x / (size / 8).max(1)) + (y / (size / 8).max(1))).is_multiple_of(2) {
            image::Rgba([colour[0], colour[1], colour[2], 255])
        } else {
            image::Rgba([235, 235, 235, 255])
        }
    });
    image.save(path).map_err(std::io::Error::other)
}

/// Write a `size`×`size` photo-like test card for texture quality measurement: smooth hue and
/// lightness gradients, soft shading, hard-edged rings, fine value-noise detail and a neutral
/// grey ramp, with an alpha ramp when `alpha` is set (otherwise opaque). Deterministic.
///
/// # Errors
/// I/O or encoding failure.
pub fn write_test_card_png(path: &Path, size: u32, alpha: bool) -> std::io::Result<()> {
    let scale = size as f32;
    let image = image::RgbaImage::from_fn(size, size, |x, y| {
        let (u, v) = (x as f32 / scale, y as f32 / scale);
        let (dx, dy) = (u - 0.5, v - 0.5);
        let radius = (dx * dx + dy * dy).sqrt();
        let hue = dy.atan2(dx) / std::f32::consts::TAU + 0.5;
        let lightness = 0.25 + 0.55 * (1.0 - v) + 0.15 * (u * 9.0).sin() * (v * 7.0).cos();
        let ring = if (radius * 14.0).fract() < 0.18 {
            0.55
        } else {
            1.0
        };
        let detail = value_noise(u * 48.0, v * 48.0, 0.5, 7) - 0.5;
        let mut rgb = [0.0, 1.0 / 3.0, 2.0 / 3.0].map(|offset: f32| {
            let channel = ((hue + offset) * std::f32::consts::TAU).cos() * 0.5 + 0.5;
            (lightness * (0.35 + 0.65 * channel) * ring + 0.12 * detail).clamp(0.0, 1.0)
        });
        if u > 0.75 && v > 0.75 {
            // A neutral grey ramp exposes colour-space errors in the mid-tones.
            rgb = [u * 4.0 - 3.0; 3];
        }
        let a = if alpha { 0.15 + 0.85 * u } else { 1.0 };
        image::Rgba([
            unit_byte(rgb[0]),
            unit_byte(rgb[1]),
            unit_byte(rgb[2]),
            unit_byte(a),
        ])
    });
    image.save(path).map_err(std::io::Error::other)
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to [0, 255] first"
)]
pub(super) fn unit_byte(value: f32) -> u8 {
    (value * 255.0).round().clamp(0.0, 255.0) as u8
}

/// Write a `size`³ cloud-like density volume: a soft-edged ellipsoid modulated by value noise.
///
/// # Errors
/// I/O failure.
pub fn write_cloud_volume(path: &Path, size: u32, seed: u32) -> std::io::Result<()> {
    let mut voxels = Vec::with_capacity((size * size * size) as usize);
    let s = size as f32;
    for z in 0..size {
        for y in 0..size {
            for x in 0..size {
                let p = [
                    x as f32 / s * 2.0 - 1.0,
                    y as f32 / s * 2.0 - 1.0,
                    z as f32 / s * 2.0 - 1.0,
                ];
                let shape = 1.0 - (p[0] * p[0] + 2.5 * p[1] * p[1] + p[2] * p[2]).sqrt();
                let noise = value_noise(x as f32 / 6.0, y as f32 / 6.0, z as f32 / 6.0, seed);
                let density = (shape * 1.6 + (noise - 0.5) * 0.9).clamp(0.0, 1.0);
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "density is clamped to [0, 1]"
                )]
                voxels.push((density * 255.0).round() as u8);
            }
        }
    }
    crate::fs::write(path, encode_volume(size, size, size, &voxels))
}

fn lattice(x: i32, y: i32, z: i32, seed: u32) -> f32 {
    let mut h = (x.cast_unsigned()).wrapping_mul(0x8da6_b343)
        ^ (y.cast_unsigned()).wrapping_mul(0xd816_3841)
        ^ (z.cast_unsigned()).wrapping_mul(0xcb1a_b31f)
        ^ seed.wrapping_mul(0x1656_67b1);
    h ^= h >> 15;
    h = h.wrapping_mul(0x2c1b_3c6d);
    h ^= h >> 12;
    (h & 0xffff) as f32 / 65535.0
}

#[expect(
    clippy::cast_possible_truncation,
    reason = "lattice coordinates of small demo volumes"
)]
fn value_noise(x: f32, y: f32, z: f32, seed: u32) -> f32 {
    let (xi, yi, zi) = (x.floor() as i32, y.floor() as i32, z.floor() as i32);
    let smooth = |t: f32| t * t * (3.0 - 2.0 * t);
    let (fx, fy, fz) = (
        smooth(x - x.floor()),
        smooth(y - y.floor()),
        smooth(z - z.floor()),
    );
    let mix = |a: f32, b: f32, t: f32| a + (b - a) * t;
    let corner = |dx: i32, dy: i32, dz: i32| lattice(xi + dx, yi + dy, zi + dz, seed);
    mix(
        mix(
            mix(corner(0, 0, 0), corner(1, 0, 0), fx),
            mix(corner(0, 1, 0), corner(1, 1, 0), fx),
            fy,
        ),
        mix(
            mix(corner(0, 0, 1), corner(1, 0, 1), fx),
            mix(corner(0, 1, 1), corner(1, 1, 1), fx),
            fy,
        ),
        fz,
    )
}
