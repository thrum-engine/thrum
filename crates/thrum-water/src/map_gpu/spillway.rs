//! Both shores can carry flow immediately after reversal. Their
//! downhill paths stay on disjoint sides of the surveyed divide, so
//! they can share one bed rectangle with a body tag in the spare lane.
use super::{Map, MapGpu, lattice::write_rectangle};

impl MapGpu {
    #[expect(
        clippy::cast_possible_truncation,
        reason = "bed rectangles fit one texture layer and samples use GPU metres"
    )]
    pub(super) fn upload_spill(&mut self, queue: &wgpu::Queue, map: &Map, layer: u32) {
        for body in &mut self.record.bodies {
            if body.layers[0] == 1 {
                body.layers[2] = 0;
                body.ends[1][0] = body.level[0] + body.level[1];
            }
        }
        let Some(first) = map.spill_patch() else {
            return;
        };
        let [mut x, mut z] = first.origin;
        let (mut right, mut end) = (x + first.size[0], z + first.size[1]);
        for patch in map.spill_patches().skip(1) {
            let [u, v] = patch.origin;
            x = x.min(u);
            z = z.min(v);
            right = right.max(u + patch.size[0]);
            end = end.max(v + patch.size[1]);
        }
        let (width, height) = (right - x, end - z);
        let pixels = &mut self.support[..width * height];
        pixels.fill([0.; 4]);
        for patch in map.spill_patches() {
            let tag = (patch.body + 1) as f32;
            for (here, there) in [(patch.body, patch.upstream), (patch.upstream, patch.body)] {
                let body = &mut self.record.bodies[here];
                body.layers[2] = layer;
                body.ends[0] = [x as f32, z as f32, width as f32, height as f32];
                body.ends[1][1] = (here + 1) as f32;
                body.ends[1][2] = there as f32;
            }
            self.record.bodies[patch.body].ends[1][0] = patch.upper as f32;
            let start = (patch.origin[1] - z) * width + (patch.origin[0] - x);
            for (j, row) in patch.columns.chunks_exact(patch.size[0]).enumerate() {
                let at = start + j * width;
                for (pixel, &[d, u, v]) in pixels[at..].iter_mut().zip(row) {
                    if d != 0. || u != 0. || v != 0. {
                        debug_assert_eq!(pixel[3].to_bits(), 0);
                        *pixel = [d as f32, u as f32, v as f32, tag];
                    }
                }
            }
        }
        write_rectangle(
            queue,
            &self.texture,
            layer,
            pixels,
            [0; 2],
            wgpu::Extent3d {
                width: width as u32,
                height: height as u32,
                depth_or_array_layers: 1,
            },
        );
    }
}
