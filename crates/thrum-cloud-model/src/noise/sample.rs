//! Sample the field's seeded volumes with the same channels and wrapping as the GPU.
use super::{
    BANK_NOISE_PERIOD, DETAIL_PERIOD, DETAIL_SIZE, SHAPE_PERIOD, interpolate, lattice,
    texels::{SHAPE_SIZE, unorm},
    volume,
};
use crate::Field;

impl Field {
    pub(crate) fn bank_shape(&self, point: [f64; 3], height: f64, deck: f64) -> f64 {
        let smoothstep = |low, high, value| crate::smooth((value - low) / (high - low));
        let weight = smoothstep(0.12, 0.45, deck) * (1.0 - smoothstep(0.73, 0.98, deck));
        if weight == 0.0 {
            return 1.0;
        }
        // Match the wrapped GPU phases before scaling either octave.
        let broad = |x: f64| x.rem_euclid(BANK_NOISE_PERIOD) / BANK_NOISE_PERIOD * SHAPE_PERIOD;
        let swell = self.shape_noise([broad(point[0]), 0.31 * SHAPE_PERIOD, broad(point[2])]);
        let bank_height = smoothstep(0.32, 0.68, swell);
        let octave = [2.0, 3.0, 2.0];
        let billow = self.shape_noise(std::array::from_fn(|axis| {
            point[axis].rem_euclid(SHAPE_PERIOD) * octave[axis]
        }));
        let bottom = 0.05 + 0.59 * bank_height + 0.08 * billow;
        let top = 0.55 + 0.45 * bank_height;
        let interval = smoothstep(0.78 * bottom, bottom + 0.12, height)
            * (1.0 - smoothstep(top - 0.18, top, height));
        let separation = smoothstep(0.20, 0.48, swell + 0.16 * billow);
        1.0 - weight + weight * interval * (0.28 + 0.72 * separation)
    }

    pub(crate) fn shape_noise(&self, point: [f64; 3]) -> f64 {
        self.shape_volume(point)[0]
    }

    /// The broad, the middle and the fine octave of the shape volume, each on its own.
    pub(crate) fn shape_octaves(&self, point: [f64; 3]) -> [f64; 3] {
        let [_, broad, middle, fine] = self.shape_volume(point);
        [broad, middle, fine]
    }

    /// The four channels of the shape volume: the sum of its octaves, then each octave.
    fn shape_volume(&self, point: [f64; 3]) -> [f64; 4] {
        volume(point, SHAPE_PERIOD, SHAPE_SIZE, |texel, uv| {
            self.texels.lookup(texel, || {
                let octaves = [
                    self.billow(uv, 8, 50),
                    self.billow(uv, 20, 53),
                    self.billow(uv, 50, 56),
                ];
                let sum = 0.55 * octaves[0] + 0.30 * octaves[1] + 0.15 * octaves[2];
                let [broad, middle, fine] =
                    octaves.map(|octave| ((octave - 0.15) / 0.68).clamp(0.0, 1.0));
                [((sum - 0.22) / 0.56).clamp(0.0, 1.0), broad, middle, fine]
            })
        })
    }

    pub(crate) fn detail_noise(&self, point: [f64; 3]) -> f64 {
        volume(point, DETAIL_PERIOD, DETAIL_SIZE, |_, uv| {
            let (site, f) = lattice(uv.map(|x| x * 32.0));
            let [value] = interpolate(f.map(crate::smooth), |offset| {
                let [x, y, z] = std::array::from_fn(|i| (site[i] + offset[i]).rem_euclid(32));
                [self.random(x, y, z, 41)]
            });
            [f64::from(unorm(value)) / 255.0]
        })[0]
    }

    fn billow(&self, uv: [f64; 3], period: i64, stream: u32) -> f64 {
        let (site, local) = lattice(uv.map(|x| x * period as f64));
        let mut nearest: f64 = 9.0;
        for z in -1..=1 {
            for y in -1..=1 {
                for x in -1..=1 {
                    let offset = [x, y, z];
                    let [i, j, k] =
                        std::array::from_fn(|axis| (site[axis] + offset[axis]).rem_euclid(period));
                    let mut distance = 0.0;
                    for axis in 0..3 {
                        let centre = self.random(i, j, k, stream + [0, 1, 2][axis]);
                        let delta = offset[axis] as f64 + centre - local[axis];
                        distance += delta * delta;
                    }
                    nearest = nearest.min(distance);
                }
            }
        }
        (1.0 - nearest.sqrt()).max(0.0)
    }
}
